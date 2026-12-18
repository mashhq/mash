//! The one long-running process of a service without containers. It starts
//! `PostgreSQL`, Qdrant and the Mash server in that order, starts one again
//! when it exits, and stops them in the reverse order when it is told to
//! stop. It never restarts a program for being slow: only for having exited.
use super::layout::Layout;
use super::state::{Child, Phase, Ports, State};
use crate::AppError;
use crate::platform::daemon::{self, Signal};
use mash_model::file_lock::FileLock;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// A log this large is set aside when the owner starts.
const LOG_BYTES: u64 = 16 * 1024 * 1024;

#[cfg(test)]
mod tests;

/// How one program is started and stopped.
#[derive(Debug, Clone)]
pub(super) struct Launch {
    pub(super) child: Child,
    pub(super) program: PathBuf,
    pub(super) arguments: Vec<OsString>,
    /// Further arguments for its first start only, never for a restart.
    pub(super) once: Vec<OsString>,
    /// Its settings and credentials: never on its command line.
    pub(super) environment: Vec<(String, String)>,
    /// Variables of this user's environment it must not see, by the start
    /// of their names: `PG` for `PostgreSQL`, whose own are for another one.
    pub(super) without: &'static [&'static str],
    pub(super) directory: PathBuf,
    pub(super) port: u16,
    pub(super) stop: Signal,
    /// How long it has to exit once asked.
    pub(super) grace: Duration,
}

/// When a program that exited is started again, and when no longer.
#[derive(Debug, Clone, Copy)]
pub(super) struct Policy {
    /// The pause before the first restart; each further one doubles it.
    pub(super) first_delay: Duration,
    pub(super) longest_delay: Duration,
    /// This many exits within `window` end the restarts.
    pub(super) limit: usize,
    pub(super) window: Duration,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            first_delay: Duration::from_secs(1),
            longest_delay: Duration::from_secs(30),
            limit: 5,
            window: Duration::from_mins(5),
        }
    }
}

/// Everything the owner runs.
pub(super) struct Plan {
    pub(super) layout: Layout,
    pub(super) version: String,
    pub(super) ports: Ports,
    /// In starting order.
    pub(super) launches: Vec<Launch>,
}

/// The state file and what is in it now.
struct Board {
    layout: Layout,
    state: Mutex<State>,
}

impl Board {
    fn update(&self, child: Child, change: impl FnOnce(&mut super::state::ChildState)) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(entry) = state.children.iter_mut().find(|entry| entry.child == child) {
            change(entry);
        }
        if let Err(error) = state.write(&self.layout) {
            eprintln!("mash service: cannot write the state file: {error}");
        }
    }
}

fn spawn(
    launch: &Launch,
    once: &[OsString],
    layout: &Layout,
) -> std::io::Result<tokio::process::Child> {
    let mut command = tokio::process::Command::new(&launch.program);
    super::database::without_variables(&mut command, launch.without);
    let log = super::database::append(&layout.log(launch.child.name()))
        .map_err(|error| std::io::Error::other(error.error.message))?;
    command
        .args(&launch.arguments)
        .args(once)
        .envs(launch.environment.iter().map(|(name, value)| (name, value)))
        .current_dir(&launch.directory)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()
}

/// Ask a program to stop. PostgreSQL may still be checkpointing after the
/// command's observation bound: retain ownership and wait, never kill it.
async fn stop(process: &mut tokio::process::Child, launch: &Launch) {
    if let Some(pid) = process.id() {
        let _ = daemon::signal(pid, launch.stop);
    }
    let waited = super::shutdown::waiting(
        tokio::time::timeout(launch.grace, process.wait()),
        launch.child.name(),
    )
    .await;
    if !matches!(waited, Ok(Ok(_))) {
        if launch.child == Child::Postgres {
            eprintln!(
                "mash service: PostgreSQL is still shutting down; leaving it alive and waiting for its checkpoint"
            );
            loop {
                match super::shutdown::waiting(process.wait(), launch.child.name()).await {
                    Ok(_) => return,
                    Err(error) => {
                        eprintln!(
                            "mash service: PostgreSQL exit is unconfirmed ({error}); retaining ownership"
                        );
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
            }
        }
        eprintln!(
            "mash service: {} did not stop in {} s and was ended",
            launch.child.name(),
            launch.grace.as_secs()
        );
        let _ = process.kill().await;
    }
}

/// Wait until the owner says to stop.
async fn told(stopping: &mut watch::Receiver<bool>) {
    let _ = stopping.wait_for(|stop| *stop).await;
}

/// Run one program until `stopping` says to stop, starting it again when it
/// exits. `started` is told once the first attempt was made.
async fn supervise(
    launch: Launch,
    policy: Policy,
    board: Arc<Board>,
    mut stopping: watch::Receiver<bool>,
    started: tokio::sync::oneshot::Sender<()>,
) {
    let child = launch.child;
    let mut started = Some(started);
    let mut exits: VecDeque<Instant> = VecDeque::new();
    let mut delay = policy.first_delay;
    let mut once = launch.once.clone();
    loop {
        let began = Instant::now();
        let spawned = spawn(&launch, &once, &board.layout);
        once.clear();
        // A database the server refuses to migrate stays refused: starting
        // it again cannot help, and the server said what to do instead.
        let mut refused = None;
        let error = match spawned {
            Err(error) => format!("could not be started: {error}"),
            Ok(mut process) => {
                let pid = process.id();
                eprintln!("mash service: started {}", child.name());
                board.update(child, |entry| {
                    entry.phase = Phase::Running;
                    entry.pid = pid;
                });
                if let Some(started) = started.take() {
                    let _ = started.send(());
                }
                tokio::select! {
                    status = process.wait() => match status {
                        Ok(status) => {
                            refused = super::refusal::schema(
                                child,
                                status.code(),
                                &board.layout.log(child.name()),
                            );
                            format!("exited ({status})")
                        }
                        Err(error) => format!("could not be waited for: {error}"),
                    },
                    () = told(&mut stopping) => {
                        stop(&mut process, &launch).await;
                        eprintln!("mash service: stopped {}", child.name());
                        board.update(child, |entry| {
                            entry.phase = Phase::Stopped;
                            entry.pid = None;
                        });
                        return;
                    }
                }
            }
        };
        if let Some(started) = started.take() {
            let _ = started.send(());
        }
        count_exit(&mut exits, &mut delay, began, policy);
        let log = board.layout.log(child.name());
        if let Some(message) = refused {
            let error = format!(
                "refused the history database, so it is not started again. {message} Its output is in {}",
                log.display()
            );
            give_up(&board, child, error);
            told(&mut stopping).await;
            board.update(child, |entry| entry.phase = Phase::Stopped);
            return;
        }
        if exits.len() >= policy.limit {
            let error = format!(
                "{error}; it exited {} times within {} s, so it is not started again. Its output is in {}",
                exits.len(),
                policy.window.as_secs(),
                log.display()
            );
            give_up(&board, child, error);
            told(&mut stopping).await;
            board.update(child, |entry| entry.phase = Phase::Stopped);
            return;
        }
        eprintln!(
            "mash service: {} {error}; starting it again in {} ms",
            child.name(),
            delay.as_millis()
        );
        board.update(child, |entry| {
            entry.phase = Phase::Restarting;
            entry.pid = None;
            entry.restarts += 1;
            entry.last_error = Some(format!("{error}. Its output is in {}", log.display()));
        });
        tokio::select! {
            () = tokio::time::sleep(delay) => {}
            () = told(&mut stopping) => {
                board.update(child, |entry| entry.phase = Phase::Stopped);
                return;
            }
        }
        delay = (delay * 2).min(policy.longest_delay);
    }
}

/// Count an exit of a program started at `began` among those within the
/// policy's window.
fn count_exit(exits: &mut VecDeque<Instant>, delay: &mut Duration, began: Instant, policy: Policy) {
    let now = Instant::now();
    if now.duration_since(began) > policy.window {
        // It ran well for a while: this exit begins a new count.
        exits.clear();
        *delay = policy.first_delay;
    }
    exits.push_back(now);
    while exits
        .front()
        .is_some_and(|first| now.duration_since(*first) > policy.window)
    {
        exits.pop_front();
    }
}

/// Record that `child` is not started again, and why.
fn give_up(board: &Board, child: Child, error: String) {
    eprintln!("mash service: {} {error}", child.name());
    board.update(child, |entry| {
        entry.phase = Phase::Failed;
        entry.pid = None;
        entry.last_error = Some(error);
    });
}

fn answers(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(
        &(std::net::Ipv4Addr::LOCALHOST, port).into(),
        Duration::from_millis(500),
    )
    .is_ok()
}

/// Stop programs an owner that was killed left running: they hold the ports
/// and the data this owner's programs need. One counts as left over only
/// when the process the last owner recorded is alive and its port answers.
async fn stop_leftovers(plan: &Plan, previous: Option<&State>) -> Result<(), AppError> {
    // The retired program has no launch description anymore. A recorded PID
    // could have been reused, so never guess which process to signal. Refuse
    // even without an answering port: the old writer may still be draining.
    if let Some(pid) = previous
        .and_then(|state| state.child(Child::Insights))
        .and_then(|entry| entry.pid)
        .filter(|pid| daemon::alive(*pid))
    {
        return Err(AppError::shared(format!(
            "An earlier Insights writer is still recorded as process {pid}. Stop the earlier service and verify that writer has exited, then retry. No replacement was started and its saved reports were left untouched."
        )));
    }
    for launch in plan.launches.iter().rev() {
        let recorded = if launch.child == Child::Postgres {
            // PostgreSQL records itself in its data directory.
            std::fs::read_to_string(plan.layout.postgres().join("postmaster.pid"))
                .ok()
                .and_then(|text| text.lines().next()?.trim().parse().ok())
        } else {
            previous
                .and_then(|state| state.child(launch.child))
                .and_then(|entry| entry.pid)
        };
        let Some(pid) = recorded.filter(|pid| daemon::alive(*pid) && answers(launch.port)) else {
            continue;
        };
        eprintln!(
            "mash service: stopping {} (process {pid}) left by an earlier owner",
            launch.child.name()
        );
        let _ = daemon::signal(pid, launch.stop);
        let asked = Instant::now();
        while daemon::alive(pid) {
            if asked.elapsed() > launch.grace {
                if launch.child == Child::Postgres {
                    return Err(AppError::shared(
                        "PostgreSQL from the earlier owner is still shutting down. It was left alive to finish its checkpoint; no replacement was started.",
                    ));
                }
                let _ = daemon::signal(pid, Signal::Kill);
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    Ok(())
}

fn set_aside_large_logs(layout: &Layout) {
    for child in Child::ORDER {
        let log = layout.log(child.name());
        if std::fs::metadata(&log).is_ok_and(|metadata| metadata.len() > LOG_BYTES) {
            let _ = std::fs::rename(&log, log.with_extension("log.1"));
        }
    }
}

/// Claim the service before reading settings or writing any startup files.
pub(super) fn claim(layout: &Layout) -> Result<FileLock, AppError> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    crate::platform::private_file(&mut options);
    let file = options.open(layout.lock()).map_err(AppError::io)?;
    let lock = FileLock::try_exclusive(file)
        .map_err(AppError::io)?
        .ok_or_else(|| {
            AppError::conflict(format!(
                "The Mash service in {} is already running: another owner holds {}.",
                layout.root.display(),
                layout.lock().display()
            ))
        })?;
    super::deployment::restore::unblocked(layout)?;
    Ok(lock)
}

#[cfg(test)]
pub(super) async fn run(
    plan: Plan,
    policy: Policy,
    stopped: impl Future<Output = ()>,
) -> Result<(), AppError> {
    let lock = claim(&plan.layout)?;
    run_claimed(plan, policy, lock, stopped).await
}

/// Keep the lock acquired before preparation until every child stops.
pub(super) async fn run_claimed(
    mut plan: Plan,
    policy: Policy,
    lock: FileLock,
    stopped: impl Future<Output = ()>,
) -> Result<(), AppError> {
    super::deployment::admission::bind(&mut plan)?;
    let previous = State::read(&plan.layout);
    stop_leftovers(&plan, previous.as_ref()).await?;
    set_aside_large_logs(&plan.layout);
    let children: Vec<Child> = plan.launches.iter().map(|launch| launch.child).collect();
    let state = State::new(&plan.version, plan.ports, &children);
    state.write(&plan.layout).map_err(AppError::io)?;
    let board = Arc::new(Board {
        layout: plan.layout.clone(),
        state: Mutex::new(state),
    });
    let mut running = Vec::new();
    tokio::pin!(stopped);
    let mut interrupted = false;
    for launch in plan.launches {
        let (stop, stopping) = watch::channel(false);
        let (started, first) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(supervise(
            launch,
            policy,
            Arc::clone(&board),
            stopping,
            started,
        ));
        running.push((stop, task));
        // The next program starts once this one was.
        tokio::select! {
            _ = first => {}
            () = &mut stopped => {
                interrupted = true;
                break;
            }
        }
    }
    if !interrupted {
        stopped.await;
    }
    eprintln!("mash service: stopping");
    for (stop, task) in running.into_iter().rev() {
        let _ = stop.send(true);
        let _ = task.await;
    }
    drop(lock);
    Ok(())
}
