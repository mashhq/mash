//! Own the Job Object for a connector and its descendants.
use process_wrap::tokio::{ChildWrapper, CommandWrap, CommandWrapper, JobObject, KillOnDrop};
use std::{io, process::ExitStatus, sync::Arc, time::Duration};
use tokio::process::{ChildStdin, ChildStdout, Command};
use win_custody::{Job, JobLimits};

const MEMORY_LIMIT: usize = 4 * 1024 * 1024 * 1024;
type Pipes = (Child, Option<ChildStdin>, Option<ChildStdout>);

pub struct Child {
    inner: Box<dyn ChildWrapper>,
    _memory_job: Arc<Job>,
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
    let memory_job = Arc::new(Job::create(
        &JobLimits::new().job_memory(bytes).kill_on_close(true),
    )?);
    let mut wrapped = CommandWrap::from(command);
    // JobObject starts the process suspended. It resumes the process after the
    // earlier wrapper has assigned it to the outer resource job.
    wrapped
        .wrap(ApplyMemoryLimit(Arc::clone(&memory_job)))
        .wrap(KillOnDrop)
        .wrap(JobObject);
    let mut inner = wrapped.spawn()?;
    let input = inner.stdin().take();
    let output = inner.stdout().take();
    Ok((
        Child {
            inner,
            _memory_job: memory_job,
        },
        input,
        output,
    ))
}

impl Child {
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.inner.try_wait()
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
    use super::*;
    use std::{env, process::Stdio, thread};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

    const ROLE: &str = "MASH_CONNECTOR_JOB_TEST_ROLE";
    const FIXTURE: &str = "platform::connector::windows::tests::connector_job_fixture";
    const READY: &str = "connector job descendant ready";
    const TEST_MEMORY_LIMIT: usize = 128 * 1024 * 1024;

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
