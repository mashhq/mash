use crate::core::Request;
use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use crate::AppError;
use mash_model::file_lock::{self, FileLock};

mod heartbeat;
pub(crate) mod request;
mod service;
pub use heartbeat::check_in;
pub(crate) use service::{Service, installed_definition, service};

const RETRY: Duration = Duration::from_secs(30);
const RECONCILE: Duration = Duration::from_secs(300);
const STANDBY_POLL: Duration = Duration::from_secs(1);
/// The shortest pause after a pass before changes may start another.
const REST: Duration = Duration::from_secs(30);
/// A pass is followed by a pause this many times its own length, so a machine
/// whose histories never stop changing spends at most a fifth of its time indexing.
const REST_FACTOR: u32 = 4;
/// The shortest pause after a pass before a request (`request`) may start
/// another; after a pass a request started, the pause is also at least as
/// long as that pass took.
const ASKED: Duration = Duration::from_secs(2);

/// Observe the leader lock without creating files or registering a watcher.
/// A held lock is evidence of leadership, not successful indexing or freshness.
pub fn active(queue: &Path) -> std::io::Result<bool> {
    let mut path = std::fs::canonicalize(queue)?.into_os_string();
    path.push(".watch-lock");
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    file_lock::held_exclusive(&file)
}

#[test]
fn freshness_probe_observes_lock_ownership_not_file_existence() {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("ingestion");
    std::fs::create_dir(&database).unwrap();
    assert!(!active(&database).unwrap());
    let path = directory.path().join("ingestion.watch-lock");
    assert!(!path.exists());
    let leader = try_lead(&path).unwrap().unwrap();
    assert!(active(&database).unwrap());
    drop(leader);
    assert!(!active(&database).unwrap());
    assert!(try_lead(&path).unwrap().is_some());
    let other_probe = std::fs::File::open(&path).unwrap();
    other_probe.lock_shared().unwrap();
    assert!(!active(&database).unwrap());
    assert!(active(&directory.path().join("missing")).is_err());
}

/// Whether this process indexes its configured histories or waits for the leader to exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Leader,
    Standby,
}

/// One watcher per client directory across processes. The leader holds an
/// exclusive advisory lock beside its upload queue for as long as it watches. The operating
/// system releases it when the holder exits or crashes.
fn lock_path(request: &Request) -> Result<PathBuf, AppError> {
    let configuration = crate::config::load(request.paths.config.as_deref())?;
    let directory = configuration
        .path
        .parent()
        .ok_or_else(|| AppError::configuration("configuration path has no parent directory"))?
        .join("ingestion");
    crate::platform::durable::directory(&directory).map_err(AppError::io)?;
    let mut path = std::fs::canonicalize(directory)
        .map_err(AppError::io)?
        .into_os_string();
    path.push(".watch-lock");
    Ok(path.into())
}

fn try_lead(path: &Path) -> Result<Option<FileLock>, AppError> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|_| AppError::configuration(format!("cannot open {}", path.display())))?;
    FileLock::try_exclusive(file)
        .map_err(|_| AppError::internal(format!("cannot lock {}", path.display())))
}

pub(crate) struct Targets {
    pub(crate) roots: Vec<PathBuf>,
    pub(crate) files: Vec<PathBuf>,
}

impl Targets {
    fn relevant(&self, event: &Event) -> bool {
        if matches!(event.kind, EventKind::Access(_)) {
            return false;
        }
        event.need_rescan()
            || event.paths.iter().any(|path| {
                self.files
                    .iter()
                    .any(|file| file == path || file.starts_with(path))
                    || self.roots.iter().any(|root| {
                        root.starts_with(path)
                            || (root.extension().is_some_and(|extension| {
                                matches!(extension.to_str(), Some("db" | "vscdb" | "sqlite"))
                            }) && root.parent() == path.parent()
                                && path.file_name().is_some_and(|name| {
                                    let mut wal_name =
                                        root.file_name().unwrap_or_default().to_os_string();
                                    wal_name.push("-wal");
                                    name == wal_name
                                }))
                            || (path.starts_with(root)
                                && (path.extension().is_some_and(|ext| {
                                    ext == "jsonl" || ext == "db" || ext == "sqlite"
                                }) || path.file_name().is_some_and(|name| {
                                    name.to_str().is_some_and(|n| {
                                        n.ends_with(".db-wal") || n.ends_with(".sqlite-wal")
                                    }) || name == "state.vscdb"
                                        || name == "state.vscdb-wal"
                                }) || matches!(
                                    event.kind,
                                    EventKind::Create(notify::event::CreateKind::Folder)
                                        | EventKind::Remove(notify::event::RemoveKind::Folder)
                                        | EventKind::Modify(notify::event::ModifyKind::Name(_))
                                )))
                    })
            })
    }
}

fn nearest_directory(path: &Path) -> Result<PathBuf, AppError> {
    path.ancestors()
        .find(|p| p.is_dir())
        .map(Path::to_path_buf)
        .ok_or_else(|| AppError::configuration("watch path has no existing parent directory"))
}

#[tracing::instrument(name = "watch_attach", skip_all, fields(roots = targets.roots.len()))]
fn attach(
    mut targets: Targets,
    sender: mpsc::Sender<()>,
    asks: mpsc::Sender<()>,
) -> Result<RecommendedWatcher, AppError> {
    let cwd = std::env::current_dir().map_err(|_| AppError::internal("resolve watch paths"))?;
    for path in targets.roots.iter_mut().chain(&mut targets.files) {
        if path.is_relative() {
            *path = cwd.join(&*path);
        }
    }
    let mut registrations = BTreeMap::<PathBuf, bool>::new();
    for root in &targets.roots {
        if root.is_dir() {
            registrations.insert(root.clone(), true);
        }
        let parent = root.parent().unwrap_or(root);
        registrations
            .entry(nearest_directory(parent)?)
            .or_insert(false);
    }
    for file in &targets.files {
        let parent = file.parent().unwrap_or(file);
        registrations
            .entry(nearest_directory(parent)?)
            .or_insert(false);
    }
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
        let relevant = if let Ok(event) = result {
            if request::named(&event) {
                // One pending request is sufficient; the loop reads the file.
                let _ = asks.try_send(());
            }
            targets.relevant(&event)
        } else {
            eprintln!(
                "{{\"event\":\"watch-rescan\",\"reason\":\"filesystem notification failed\"}}"
            );
            true
        };
        if relevant {
            // One pending pass is sufficient, including changes during indexing.
            let _ = sender.try_send(());
        }
    })
    .map_err(|_| AppError::internal("initialize filesystem watcher"))?;
    for (path, recursive) in registrations {
        watcher
            .watch(
                &path,
                if recursive {
                    RecursiveMode::Recursive
                } else {
                    RecursiveMode::NonRecursive
                },
            )
            .map_err(|_| AppError::configuration(format!("cannot watch {}", path.display())))?;
    }
    Ok(watcher)
}

#[derive(Default)]
struct Dirty {
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Dirty {
    fn mark(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }
    fn deadline(&self, debounce: Duration) -> Option<Instant> {
        Some((self.last? + debounce).min(self.first? + debounce.max(Duration::from_secs(10))))
    }
}

// The native watcher only signals work. All indexing stays in the existing async
// pipeline, with at most one pass active and a bounded notification queue.
pub async fn run<F, Fut>(
    request: Request,
    debounce_ms: u64,
    shutdown: watch::Receiver<bool>,
    role: impl FnMut(Role),
    refresh: F,
) -> Result<(), AppError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<bool, AppError>>,
{
    crate::semantic::indexer::scope(elect(
        request,
        debounce_ms,
        shutdown,
        role,
        refresh,
        Intervals {
            retry: RETRY,
            reconcile: RECONCILE,
            standby: STANDBY_POLL,
            rest: REST,
            asked: ASKED,
        },
    ))
    .await
}

#[derive(Clone, Copy)]
struct Intervals {
    retry: Duration,
    reconcile: Duration,
    standby: Duration,
    rest: Duration,
    /// The shortest pause after a pass before a request starts another.
    asked: Duration,
}

// A standby neither attaches filesystem watches nor indexes. Once it acquires
// the lock it watches with its own settings, starting with a full pass, so
// changes made while no process led are indexed. Stopping finishes the active
// pass before the lock (and leadership) is released.
async fn elect<F, Fut>(
    request: Request,
    debounce_ms: u64,
    mut shutdown: watch::Receiver<bool>,
    mut role: impl FnMut(Role),
    refresh: F,
    intervals: Intervals,
) -> Result<(), AppError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<bool, AppError>>,
{
    let path = {
        let request = request.clone();
        crate::blocking(move || lock_path(&request)).await?
    };
    let mut standby = false;
    let lease = loop {
        if *shutdown.borrow() {
            return Ok(());
        }
        let attempt = path.clone();
        if let Some(lease) = crate::blocking(move || try_lead(&attempt)).await? {
            break lease;
        }
        if !standby {
            standby = true;
            role(Role::Standby);
        }
        tokio::select! {
            biased;
            result = shutdown.changed() => {
                if result.is_err() { return Ok(()); }
            }
            () = tokio::time::sleep(intervals.standby) => {}
        }
    };
    role(Role::Leader);
    let result = run_with_intervals(request, debounce_ms, shutdown, refresh, intervals).await;
    drop(lease);
    result
}

async fn run_with_intervals<F, Fut>(
    request: Request,
    debounce_ms: u64,
    mut shutdown: watch::Receiver<bool>,
    mut refresh: F,
    intervals: Intervals,
) -> Result<(), AppError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<bool, AppError>>,
{
    let debounce = Duration::from_millis(debounce_ms);
    let (sender, mut receiver) = mpsc::channel(1);
    let (asks, mut asked) = mpsc::channel(1);
    let initial_request = request.clone();
    let (tx, ask) = (sender.clone(), asks.clone());
    let (mut watcher, pass_request) = crate::blocking(move || {
        let configuration = crate::config::load(initial_request.paths.config.as_deref())?;
        let targets = crate::core::watch_targets(&initial_request)?;
        Ok((
            attach(targets, tx, ask)?,
            request::path(&configuration.path),
        ))
    })
    .await?;
    let mut dirty = Dirty::default();
    let mut due = Instant::now(); // Attach before the initial scan to avoid a startup gap.
    // Agent histories change for as long as an agent works, so events alone
    // would start each pass as the last one ends.
    let mut rested = due;
    // When a request (`request`) may start the next pass, while one waits.
    let mut answer: Option<Instant> = None;
    let mut spaced = due;
    loop {
        if *shutdown.borrow() {
            break;
        }
        let deadline = dirty
            .deadline(debounce)
            .map_or(due, |event| event.max(rested).min(due));
        // A pass a request started is followed by one only after as long
        // again, so a flood of requests keeps the watcher idle half the time.
        let requested = answer.is_some_and(|answer| answer < deadline);
        let deadline = answer.map_or(deadline, |answer| answer.min(deadline));
        tokio::select! {
            biased;
            result = shutdown.changed() => {
                if result.is_err() || *shutdown.borrow() { break; }
            }
            () = tokio::time::sleep_until(deadline) => {
                dirty = Dirty::default();
                answer = None;
                let started = Instant::now();
                let request = request.clone();
                let (tx, ask) = (sender.clone(), asks.clone());
                let replacement = crate::blocking(move || attach(crate::core::watch_targets(&request)?, tx, ask)).await;
                let retry = match replacement {
                    Ok(replacement) => {
                        let previous = std::mem::replace(&mut watcher, replacement);
                        // This pass serves every request written before it
                        // starts reading; a later one stays for the next.
                        let taken = pass_request.clone();
                        crate::blocking(move || { drop(previous); request::take(&taken); Ok(()) }).await?;
                        match refresh().await {
                            Ok(retry) => retry,
                            Err(error) => { let _ = crate::write_json(&mut std::io::stderr(), &error); true }
                        }
                    }
                    Err(error) => {
                        // Retain the old watches so correcting invalid configuration wakes us.
                        let _ = crate::write_json(&mut std::io::stderr(), &error);
                        true
                    }
                };
                let finished = Instant::now();
                let rest = ((finished - started) * REST_FACTOR)
                    .max(intervals.rest)
                    .min(intervals.reconcile);
                rested = finished + rest;
                spaced = finished + if requested { (finished - started).max(intervals.asked) } else { intervals.asked };
                due = finished + if retry { intervals.retry.max(rest) } else { intervals.reconcile };
                if request::pending(&pass_request) {
                    answer = Some(spaced);
                }
            }
            event = receiver.recv() => {
                if event.is_none() { break; }
                dirty.mark(Instant::now());
            }
            Some(()) = asked.recv() => {
                // Also the request's own removal; only a file still there asks.
                if answer.is_none() && request::pending(&pass_request) {
                    answer = Some(spaced.max(Instant::now()));
                }
            }
        }
    }
    // Native watcher teardown may join its thread; keep it off the async executor.
    crate::blocking(move || {
        drop(watcher);
        Ok(())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_history_and_database_wal_events_trigger_refresh_for_file_or_directory_roots() {
        use notify::event::{AccessKind, DataChange, ModifyKind};
        let root = PathBuf::from("/histories");
        let directory = Targets {
            roots: vec![root.clone()],
            files: Vec::new(),
        };
        let database = Targets {
            roots: vec![root.join("state.db")],
            files: Vec::new(),
        };
        let custom = Targets {
            roots: vec![root.join("custom.db")],
            files: Vec::new(),
        };
        let ide = Targets {
            roots: vec![root.join("state.vscdb")],
            files: Vec::new(),
        };
        let change = |path| {
            Event::new(EventKind::Modify(ModifyKind::Data(DataChange::Content))).add_path(path)
        };
        assert!(directory.relevant(&change(root.join("state.db-wal"))));
        assert!(directory.relevant(&change(root.join("store.db"))));
        assert!(directory.relevant(&change(root.join("store.db-wal"))));
        assert!(directory.relevant(&change(root.join("state.vscdb"))));
        assert!(directory.relevant(&change(
            root.join("conversations/50000000-0000-4000-8000-000000000001.db")
        )));
        assert!(directory.relevant(&change(
            root.join("conversations/50000000-0000-4000-8000-000000000001.db-wal")
        )));
        assert!(directory.relevant(&change(root.join("state.vscdb-wal"))));
        assert!(ide.relevant(&change(root.join("state.vscdb-wal"))));
        assert!(directory.relevant(&change(root.join("opencode.db-wal"))));
        assert!(database.relevant(&change(root.join("state.db-wal"))));
        assert!(custom.relevant(&change(root.join("custom.db-wal"))));
        let codex = Targets {
            roots: vec![
                root.join("thread_history_1.sqlite"),
                root.join("state_5.sqlite"),
            ],
            files: vec![],
        };
        for name in [
            "thread_history_1.sqlite",
            "thread_history_1.sqlite-wal",
            "state_5.sqlite",
            "state_5.sqlite-wal",
        ] {
            assert!(codex.relevant(&change(root.join(name))));
            assert!(directory.relevant(&change(root.join(name))));
        }
        assert!(!custom.relevant(&change(root.join("other.db-wal"))));
        assert!(!database.relevant(
            &Event::new(EventKind::Access(AccessKind::Read)).add_path(root.join("state.db-wal"))
        ));
        assert!(!directory.relevant(&change(root.join("README.md"))));
    }

    #[tokio::test]
    async fn runtime_shutdown_finishes_the_admitted_pass_before_releasing_leadership() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config.toml");
        std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
        let completion = root.path().join("completed");
        let executable = root.path().join("mash");
        std::fs::write(&executable, "running").unwrap();
        let request = Request {
            paths: crate::core::Paths {
                config: Some(config),
                models_dir: None,
            },
            operation: crate::core::Operation::Index(crate::core::IndexRequest::default()),
        };
        let lease = crate::runtime::Lease::fixture(&request.paths, &executable);
        let lock = lock_path(&request).unwrap();
        let (stop, shutdown) = watch::channel(false);
        let entered = std::sync::Arc::new(tokio::sync::Notify::new());
        let release = std::sync::Arc::new(tokio::sync::Notify::new());
        let entered_pass = entered.clone();
        let release_pass = release.clone();
        let output = completion.clone();
        let task = tokio::spawn(async move {
            run(
                request,
                50,
                shutdown,
                |_| {},
                || {
                    lease.ensure_current().unwrap();
                    let entered = entered_pass.clone();
                    let release = release_pass.clone();
                    let output = output.clone();
                    async move {
                        entered.notify_one();
                        release.notified().await;
                        crate::blocking(move || {
                            std::fs::write(output, "completed").unwrap();
                            Ok(())
                        })
                        .await?;
                        Ok(false)
                    }
                },
            )
            .await
        });
        tokio::time::timeout(crate::test_support::HANG_GUARD, entered.notified())
            .await
            .unwrap();
        std::fs::write(executable, "replacement").unwrap();
        stop.send(true).unwrap();
        assert!(!task.is_finished());
        assert!(try_lead(&lock).unwrap().is_none());
        release.notify_one();
        tokio::time::timeout(crate::test_support::HANG_GUARD, task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(try_lead(&lock).unwrap().is_some());
        assert_eq!(std::fs::read_to_string(completion).unwrap(), "completed");
    }

    #[tokio::test]
    async fn pending_publication_retries_without_another_filesystem_event() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        std::fs::write(&config, "version = 1\n[providers]\n").unwrap();
        let request = Request {
            paths: crate::core::Paths {
                config: Some(config),
                models_dir: Some(dir.path().join("models")),
            },
            operation: crate::core::Operation::Index(crate::core::IndexRequest::default()),
        };
        let (stop, shutdown) = watch::channel(false);
        let mut passes = 0;
        let task = run_with_intervals(
            request,
            50,
            shutdown,
            || {
                passes += 1;
                let stop = stop.clone();
                let current = passes;
                async move {
                    if current == 2 {
                        stop.send(true).unwrap();
                    }
                    Ok(current == 1)
                }
            },
            Intervals {
                retry: Duration::from_millis(50),
                reconcile: Duration::from_secs(60),
                standby: STANDBY_POLL,
                rest: Duration::ZERO,
                asked: Duration::ZERO,
            },
        );
        tokio::time::timeout(Duration::from_secs(3), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(passes, 2);
    }

    #[tokio::test]
    async fn changes_during_indexing_queue_a_sequential_followup() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        let root = dir.path().join("histories");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(
            &config,
            toml::to_string(&toml::toml! {
                version = 1
                [providers.codex]
                roots = [(root.to_str().unwrap())]
            })
            .unwrap(),
        )
        .unwrap();
        let request = Request {
            paths: crate::core::Paths {
                config: Some(config),
                models_dir: Some(dir.path().join("models")),
            },
            operation: crate::core::Operation::Index(crate::core::IndexRequest::default()),
        };
        let (stop, shutdown) = watch::channel(false);
        let mut passes = 0;
        let finished = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let task = run_with_intervals(
            request,
            50,
            shutdown,
            || {
                passes += 1;
                let stop = stop.clone();
                let source = root.join("new.jsonl");
                let current = passes;
                let finished = finished.clone();
                async move {
                    if current == 1 {
                        std::fs::write(source, "changed while indexing").unwrap();
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        finished.lock().unwrap().push(Instant::now());
                    } else {
                        // The second entry is when the follow-up began.
                        finished.lock().unwrap().push(Instant::now());
                        stop.send(true).unwrap();
                    }
                    Ok(false)
                }
            },
            Intervals {
                retry: Duration::from_secs(60),
                reconcile: Duration::from_secs(60),
                standby: STANDBY_POLL,
                rest: Duration::from_millis(900),
                asked: Duration::ZERO,
            },
        );
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(passes, 2);
        // The follow-up waits out the rest after the first pass, although the
        // change that asked for it arrived while that pass was still running.
        let [first, second] = finished.lock().unwrap()[..] else {
            panic!("two passes");
        };
        assert!(second - first >= Duration::from_millis(900));
    }

    #[tokio::test]
    async fn a_request_starts_a_pass_during_the_rest_and_a_flood_comes_to_one_more() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.toml");
        std::fs::write(&config, "version = 1\n[providers]\n").unwrap();
        let asking = request::path(&config);
        let request = Request {
            paths: crate::core::Paths {
                config: Some(config),
                models_dir: Some(dir.path().join("models")),
            },
            operation: crate::core::Operation::Index(crate::core::IndexRequest::default()),
        };
        let (stop, shutdown) = watch::channel(false);
        let times = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut passes = 0;
        let task = run_with_intervals(
            request,
            50,
            shutdown,
            || {
                passes += 1;
                let (current, times, asking, stop) =
                    (passes, times.clone(), asking.clone(), stop.clone());
                async move {
                    let started = Instant::now();
                    assert!(!request::pending(&asking), "a pass takes the request first");
                    if current == 2 {
                        // Many requests while this pass runs.
                        for _ in 0..5 {
                            std::fs::write(&asking, b"").unwrap();
                            tokio::time::sleep(Duration::from_millis(60)).await;
                        }
                    }
                    if current == 3 {
                        stop.send(true).unwrap();
                    }
                    times.lock().unwrap().push((started, Instant::now()));
                    Ok(false)
                }
            },
            Intervals {
                retry: Duration::from_secs(60),
                reconcile: Duration::from_secs(60),
                standby: STANDBY_POLL,
                rest: Duration::from_secs(60),
                asked: Duration::from_millis(200),
            },
        );
        let ask = async {
            // After the first pass, rested for a minute, one request.
            while times.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            std::fs::write(&asking, b"").unwrap();
        };
        let (result, ()) = tokio::time::timeout(crate::test_support::HANG_GUARD, async {
            tokio::join!(task, ask)
        })
        .await
        .unwrap();
        result.unwrap();
        assert_eq!(passes, 3, "five requests during a pass come to one more");
        let times = times.lock().unwrap();
        let (first, second, third) = (times[0], times[1], times[2]);
        // A request after a pass the watcher started itself waits only the
        // short pause, not the minute's rest.
        assert!(second.0 - first.1 < Duration::from_secs(5));
        // The follow-up waits at least as long as the pass before it took.
        assert!(third.0 - second.1 >= second.1 - second.0);
        assert!(!request::pending(&asking));
    }

    fn election_request(dir: &Path, instance: &str) -> Request {
        let config = dir.join(instance).join("config.toml");
        Request {
            paths: crate::core::Paths {
                config: Some(config),
                models_dir: Some(dir.join("models")),
            },
            operation: crate::core::Operation::Index(crate::core::IndexRequest::default()),
        }
    }

    type Events = tokio::sync::mpsc::UnboundedSender<(usize, Option<Role>)>;

    // Each candidate reports role changes as `Some(role)` and passes as `None`.
    fn candidate(
        request: Request,
        id: usize,
        events: Events,
    ) -> (
        watch::Sender<bool>,
        tokio::task::JoinHandle<Result<(), AppError>>,
    ) {
        let (stop, shutdown) = watch::channel(false);
        let roles = events.clone();
        let task = tokio::spawn(elect(
            request,
            50,
            shutdown,
            move |role| roles.send((id, Some(role))).unwrap(),
            move || {
                events.send((id, None)).unwrap();
                async { Ok(false) }
            },
            Intervals {
                retry: Duration::from_secs(600),
                reconcile: Duration::from_secs(600),
                standby: Duration::from_millis(20),
                rest: Duration::ZERO,
                asked: Duration::ZERO,
            },
        ));
        (stop, task)
    }

    async fn next(
        events: &mut tokio::sync::mpsc::UnboundedReceiver<(usize, Option<Role>)>,
    ) -> (usize, Option<Role>) {
        tokio::time::timeout(crate::test_support::HANG_GUARD, events.recv())
            .await
            .expect("watch election event")
            .unwrap()
    }

    #[tokio::test]
    async fn one_watcher_indexes_per_client_directory_and_a_standby_takes_over_with_a_pass() {
        let dir = tempfile::tempdir().unwrap();
        // Prepare the shared configuration before any watcher starts. Rewriting it
        // for another candidate would legitimately trigger the existing leader.
        for instance in ["primary", "other"] {
            let directory = dir.path().join(instance);
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join("config.toml"), "version = 1\n[providers]\n").unwrap();
        }
        let (sender, mut events) = tokio::sync::mpsc::unbounded_channel();
        let mut candidates = Vec::new();
        for id in 0..3 {
            candidates.push(candidate(
                election_request(dir.path(), "primary"),
                id,
                sender.clone(),
            ));
        }
        let mut roles = [None; 3];
        let mut passes = [0; 3];
        while roles.iter().any(Option::is_none) || passes.iter().sum::<usize>() == 0 {
            match next(&mut events).await {
                (id, Some(role)) => roles[id] = Some(role),
                (id, None) => passes[id] += 1,
            }
        }
        let leaders: Vec<usize> = (0..3)
            .filter(|&id| roles[id] == Some(Role::Leader))
            .collect();
        assert_eq!(leaders.len(), 1, "{roles:?}");
        let leader = leaders[0];
        assert_eq!(passes[leader], 1);
        assert_eq!(passes.iter().sum::<usize>(), 1, "standbys never index");

        // Another client directory elects independently while this leader holds its lock.
        let other = candidate(election_request(dir.path(), "other"), 3, sender.clone());
        assert_eq!(next(&mut events).await, (3, Some(Role::Leader)));
        assert_eq!(next(&mut events).await, (3, None));
        other.0.send(true).unwrap();
        other.1.await.unwrap().unwrap();

        // Stopping the leader releases leadership to exactly one standby,
        // which starts with its own initial pass.
        let (stop, task) = candidates.remove(leader);
        stop.send(true).unwrap();
        task.await.unwrap().unwrap();
        let (successor, role) = next(&mut events).await;
        assert_eq!(role, Some(Role::Leader));
        assert_ne!(successor, leader);
        assert_eq!(next(&mut events).await, (successor, None));
        for (stop, task) in candidates {
            stop.send(true).unwrap();
            task.await.unwrap().unwrap();
        }
        drop(sender);
        assert_eq!(
            events.recv().await,
            None,
            "the remaining standby stayed idle"
        );
    }

    #[test]
    fn debounce_resets_until_quiet_but_continuous_writes_cannot_starve() {
        let now = Instant::now();
        let mut dirty = Dirty::default();
        dirty.mark(now);
        dirty.mark(now + Duration::from_millis(400));
        assert_eq!(
            dirty.deadline(Duration::from_secs(1)),
            Some(now + Duration::from_millis(1400))
        );
        dirty.mark(now + Duration::from_secs(12));
        assert_eq!(
            dirty.deadline(Duration::from_secs(1)),
            Some(now + Duration::from_secs(10))
        );
    }

    #[test]
    fn filter_ignores_reads_and_unrelated_files_but_tracks_removals_and_config() {
        let targets = Targets {
            roots: vec!["/history".into()],
            files: vec!["/settings/config.toml".into()],
        };
        let event = |kind, path: &str| Event::new(kind).add_path(path.into());
        assert!(!targets.relevant(&event(
            EventKind::Access(notify::event::AccessKind::Any),
            "/history/a.jsonl"
        )));
        assert!(!targets.relevant(&event(
            EventKind::Modify(notify::event::ModifyKind::Any),
            "/history/index.sqlite3"
        )));
        assert!(targets.relevant(&event(
            EventKind::Remove(notify::event::RemoveKind::File),
            "/history/a.jsonl"
        )));
        assert!(targets.relevant(&event(
            EventKind::Remove(notify::event::RemoveKind::Folder),
            "/history/nested"
        )));
        assert!(targets.relevant(&event(
            EventKind::Modify(notify::event::ModifyKind::Any),
            "/settings/config.toml"
        )));
    }
}
