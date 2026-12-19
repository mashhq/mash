//! Own the Job Object for a connector and its descendants.
use super::{PipeInput, PipeOutput};
use process_wrap::tokio::{ChildWrapper, CommandWrap, CommandWrapper, JobObject, KillOnDrop};
use std::{
    io, os::windows::process::ExitStatusExt, path::Path, process::ExitStatus, sync::Arc,
    time::Duration,
};
use tokio::process::Command;
use win_custody::{Job, JobLimits, Launch, Process};

mod grants;
mod isolation;
mod pipes;
mod profile;
pub(super) use isolation::ApprovedPaths;
use profile::OwnedProfile;

const MEMORY_LIMIT: usize = 4 * 1024 * 1024 * 1024;
const CPU_TIME_LIMIT: Duration = Duration::from_mins(30);
type Pipes = (Child, Option<PipeInput>, Option<PipeOutput>);

pub struct Child {
    inner: Running,
    job: Arc<Job>,
    // Close the job before deleting the profile held by its processes.
    _profile: Option<OwnedProfile>,
}

enum Running {
    Native(Process),
    Script(Box<dyn ChildWrapper>),
}

#[derive(Debug)]
struct ApplyMemoryLimit(Arc<Job>);

impl CommandWrapper for ApplyMemoryLimit {
    fn wrap_child(
        &mut self,
        mut child: Box<dyn ChildWrapper>,
        _command: &CommandWrap,
    ) -> io::Result<Box<dyn ChildWrapper>> {
        let result = child
            .process_handle()
            .ok_or_else(|| io::Error::other("connector process has no Windows handle"))
            .and_then(|process| self.0.assign(&process));
        if let Err(error) = result {
            let _ = child.start_kill();
            return Err(error);
        }
        Ok(child)
    }
}

pub(super) fn spawn(command: Command) -> io::Result<Pipes> {
    spawn_with_memory_limit(command, MEMORY_LIMIT)
}

fn spawn_with_memory_limit(command: Command, bytes: usize) -> io::Result<Pipes> {
    let job = resource_job(bytes, CPU_TIME_LIMIT)?;
    let prepared = command.as_std();
    let program = Path::new(prepared.get_program());
    // Rust's Command handles cmd.exe quoting for batch files. Native
    // executables can be created directly inside the resource job.
    if is_batch_file(program) {
        return spawn_script(command, job);
    }
    spawn_native(prepared, job, None)
}

fn resource_job(bytes: usize, cpu_time: Duration) -> io::Result<Arc<Job>> {
    Job::create(
        &JobLimits::new()
            .job_memory(bytes)
            .job_user_time(cpu_time)
            .kill_on_close(true),
    )
    .map(Arc::new)
}

fn is_batch_file(program: &Path) -> bool {
    program.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    })
}

fn spawn_native(
    prepared: &std::process::Command,
    job: Arc<Job>,
    profile: Option<OwnedProfile>,
) -> io::Result<Pipes> {
    let pipes::Pipes {
        input,
        output,
        child_input,
        child_output,
    } = pipes::Pipes::open()?;
    let error = win_custody::null_device()?;
    let mut launch = Launch::new(Path::new(prepared.get_program()));
    launch.env_clear().args(prepared.get_args());
    if let Some(directory) = prepared.get_current_dir() {
        launch.current_dir(directory);
    }
    for (name, value) in prepared.get_envs() {
        if let Some(value) = value {
            launch.env(name, value);
        }
    }
    if let Some(profile) = &profile {
        // Windows locates the profile when creating the process, using the
        // explicit environment block passed to CreateProcessW.
        let local_app_data = std::env::var_os("LOCALAPPDATA").ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "LOCALAPPDATA is required to launch an AppContainer connector",
            )
        })?;
        launch
            .app_container(profile.get())
            .env("LOCALAPPDATA", local_app_data);
    }
    launch
        .stdin(&child_input)
        .stdout(&child_output)
        .stderr(&error);
    let process = launch.spawn_in_job(&job)?;
    Ok((
        Child {
            inner: Running::Native(process),
            job,
            _profile: profile,
        },
        Some(input),
        Some(output),
    ))
}

fn spawn_script(command: Command, job: Arc<Job>) -> io::Result<Pipes> {
    let mut wrapped = CommandWrap::from(command);
    // JobObject starts the process suspended. It resumes the process after the
    // earlier wrapper has assigned it to the outer resource job.
    wrapped
        .wrap(ApplyMemoryLimit(Arc::clone(&job)))
        .wrap(KillOnDrop)
        .wrap(JobObject);
    let mut inner = wrapped.spawn()?;
    let input = inner.stdin().take().map(|pipe| Box::new(pipe) as PipeInput);
    let output = inner
        .stdout()
        .take()
        .map(|pipe| Box::new(pipe) as PipeOutput);
    Ok((
        Child {
            inner: Running::Script(inner),
            job,
            _profile: None,
        },
        input,
        output,
    ))
}

impl Child {
    pub(super) fn cpu_limit_reached(&self) -> bool {
        // Windows signals the Job Object when the whole job exceeds its CPU
        // time and all member processes have terminated.
        matches!(
            win_custody::wait(self.job.as_ref(), Some(Duration::ZERO)),
            Ok(win_custody::WaitOutcome::Signaled)
        )
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        match &mut self.inner {
            Running::Native(process) => Ok(process.exit_code()?.map(ExitStatus::from_raw)),
            Running::Script(process) => process.try_wait(),
        }
    }

    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        // Wait for the connector itself. The job still owns its descendants until
        // Child is dropped, even if a descendant outlives a graceful Stop.
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(status);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::grants::GrantTarget;
    use super::*;
    use std::{
        env, fs,
        io::BufRead as _,
        net::{TcpListener, TcpStream},
        path::PathBuf,
        process::Stdio,
        thread,
    };
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use win_custody::AppContainerProfile;

    const ROLE: &str = "MASH_CONNECTOR_JOB_TEST_ROLE";
    const FIXTURE: &str = "platform::connector::windows::tests::connector_job_fixture";
    const READY: &str = "connector job descendant ready";
    const TEST_MEMORY_LIMIT: usize = 128 * 1024 * 1024;
    const CONTAINER_ROOT: &str = "MASH_CONNECTOR_TEST_CONTAINER_ROOT";
    const CONTAINER_ENDPOINT: &str = "MASH_CONNECTOR_TEST_CONTAINER_ENDPOINT";
    const CONTAINER_READABLE: &str = "connector response";
    const CONTAINER_REVOKED: &str = "connector read grant revoked";

    #[test]
    #[expect(
        clippy::zombie_processes,
        reason = "the early-exit fixture leaves its descendant in the job"
    )]
    fn connector_job_fixture() {
        match env::var(ROLE).as_deref() {
            Ok(role @ ("leader" | "early-exit")) => {
                let mut descendant = std::process::Command::new(env::current_exe().unwrap())
                    .args(["--exact", FIXTURE, "--nocapture"])
                    .env(ROLE, "descendant")
                    .stdout(Stdio::inherit())
                    .spawn()
                    .unwrap();
                if role == "leader" {
                    assert!(descendant.wait().unwrap().success());
                }
            }
            Ok("descendant") => {
                println!("{READY}");
                thread::sleep(Duration::from_secs(30));
            }
            Ok(role @ ("memory-limit" | "memory-allowed")) => {
                let mut memory = Vec::<u8>::new();
                assert_eq!(
                    memory.try_reserve_exact(TEST_MEMORY_LIMIT * 2).is_ok(),
                    role == "memory-allowed"
                );
            }
            Ok("container") => container_probe(),
            Ok("cpu-budget") => loop {
                std::hint::black_box(1usize);
            },
            _ => {}
        }
    }

    #[tokio::test]
    async fn dropping_the_connector_closes_pipes_held_by_its_descendants() {
        assert_descendant_stops("leader").await;
        assert_descendant_stops("early-exit").await;
    }

    #[tokio::test]
    async fn the_connector_cannot_commit_memory_above_the_job_limit() {
        assert_memory_limit("memory-limit", TEST_MEMORY_LIMIT).await;
        assert_memory_limit("memory-allowed", TEST_MEMORY_LIMIT * 4).await;
    }

    #[tokio::test]
    async fn the_connector_reports_when_the_windows_job_exhausts_its_cpu_budget() {
        let mut command = super::super::command(&env::current_exe().unwrap());
        command.args(["--exact", FIXTURE]).env(ROLE, "cpu-budget");
        let job = resource_job(TEST_MEMORY_LIMIT, Duration::from_secs(1)).unwrap();
        let (mut child, _input, _output) = spawn_native(command.as_std(), job, None).unwrap();
        let status = tokio::time::timeout(Duration::from_secs(15), child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(!status.success());
        assert!(super::super::resource_limit_reason(&child).is_some());
    }

    fn container_probe() {
        let root = PathBuf::from(env::var_os(CONTAINER_ROOT).unwrap());
        let nested = root.join("history").join("nested");
        let allowed = nested.join("visible");
        let created_after_grant = nested.join("new");
        assert_eq!(fs::read_to_string(&allowed).unwrap(), "allowed");
        assert_eq!(
            fs::read_to_string(&created_after_grant).unwrap(),
            "new entry"
        );
        assert_eq!(
            fs::write(&allowed, "changed").unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            fs::read_to_string(root.join("private")).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        let endpoint = env::var(CONTAINER_ENDPOINT).unwrap().parse().unwrap();
        assert!(TcpStream::connect_timeout(&endpoint, Duration::from_secs(2)).is_err());
        let mut input = io::stdin().lock();
        let mut frame = String::new();
        input.read_line(&mut frame).unwrap();
        assert_eq!(frame, "connector request\n");
        println!("{CONTAINER_READABLE}");

        frame.clear();
        input.read_line(&mut frame).unwrap();
        assert_eq!(frame, "check revoked grant\n");
        for path in [allowed, created_after_grant] {
            assert_eq!(
                fs::read_to_string(path).unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        }
        println!("{CONTAINER_REVOKED}");
    }

    #[tokio::test]
    async fn app_container_can_use_pipes_in_the_resource_job() {
        let fixture = tempfile::tempdir().unwrap();
        let package = fixture.path().join("reader");
        fs::create_dir(&package).unwrap();
        let history = fixture.path().join("history");
        let nested = history.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("visible"), "allowed").unwrap();
        fs::write(fixture.path().join("private"), "denied").unwrap();
        let executable = package.join("fixture.exe");
        fs::copy(env::current_exe().unwrap(), &executable).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = listener.local_addr().unwrap();
        drop(TcpStream::connect(endpoint).unwrap());

        let (profile, name) = OwnedProfile::create(&fixture.path().join("profiles")).unwrap();
        profile
            .get()
            .grant_path(&package, win_custody::AppContainerAccess::ReadExecute)
            .unwrap();
        let sid = profile.get().sid_string().unwrap();
        let history_access = GrantTarget::open(&history).unwrap();
        history_access.grant_read(&sid).unwrap();
        fs::write(nested.join("new"), "new entry").unwrap();
        let mut command = super::super::command(&executable);
        command
            .args(["--exact", FIXTURE, "--nocapture"])
            .current_dir(&package)
            .env(ROLE, "container")
            .env(CONTAINER_ROOT, fixture.path())
            .env(CONTAINER_ENDPOINT, endpoint.to_string());
        let job = Arc::new(
            Job::create(
                &JobLimits::new()
                    .job_memory(MEMORY_LIMIT)
                    .kill_on_close(true),
            )
            .unwrap(),
        );
        let (mut child, input, output) =
            spawn_native(command.as_std(), job, Some(profile)).unwrap();
        let Running::Native(process) = &child.inner else {
            panic!("expected a native launch")
        };
        assert!(process.is_app_container().unwrap());
        let mut input = input.unwrap();
        let mut output = BufReader::new(output.unwrap());
        let mut report = String::new();
        let status = tokio::time::timeout(Duration::from_secs(15), async {
            input.write_all(b"connector request\n").await.unwrap();
            input.flush().await.unwrap();
            while !report.contains(CONTAINER_READABLE) {
                assert_ne!(output.read_line(&mut report).await.unwrap(), 0, "{report}");
            }
            history_access.revoke_read(&sid).unwrap();
            assert_eq!(
                fs::read_to_string(nested.join("visible")).unwrap(),
                "allowed"
            );
            input.write_all(b"check revoked grant\n").await.unwrap();
            input.flush().await.unwrap();
            output.read_to_string(&mut report).await.unwrap();
            child.wait().await.unwrap()
        })
        .await
        .unwrap();
        drop(child);
        let reopened =
            AppContainerProfile::create_or_open(&name, "Mash connector test", "Cleanup probe")
                .unwrap();
        assert!(reopened.was_created(), "the launch left its profile behind");
        reopened.delete().unwrap();
        assert!(status.success(), "{report}");
        assert!(report.contains(CONTAINER_REVOKED), "{report}");
    }

    async fn assert_memory_limit(role: &str, bytes: usize) {
        let mut command = super::super::command(&env::current_exe().unwrap());
        command.args(["--exact", FIXTURE]).env(ROLE, role);
        let (mut child, _input, output) = spawn_with_memory_limit(command, bytes).unwrap();
        let mut output = output.unwrap();
        let mut log = String::new();
        let status = tokio::time::timeout(Duration::from_secs(10), async {
            output.read_to_string(&mut log).await.unwrap();
            child.wait().await.unwrap()
        })
        .await
        .unwrap();
        assert!(status.success(), "{log}");
    }

    async fn assert_descendant_stops(role: &str) {
        let mut command = super::super::command(&env::current_exe().unwrap());
        command
            .args(["--exact", FIXTURE, "--nocapture"])
            .env(ROLE, role);
        let super::super::Spawned {
            mut child,
            input,
            output,
        } = super::super::spawn(command).unwrap();
        let mut output = BufReader::new(output);
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(10), async {
            while output.read_line(&mut line).await.unwrap() != 0 {
                if line.contains(READY) {
                    return;
                }
                line.clear();
            }
            panic!("connector fixture exited before starting its descendant");
        })
        .await
        .unwrap();
        if role == "early-exit" {
            let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
                .await
                .expect("the leader can exit before the descendant")
                .unwrap();
            assert!(status.success());
        }
        drop(child);
        drop(input);
        tokio::time::timeout(Duration::from_secs(5), output.read_to_end(&mut Vec::new()))
            .await
            .expect("the descendant must release the pipe promptly")
            .unwrap();
    }
}
