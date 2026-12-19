use mash_model::provider::Provider;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher, event::ModifyKind};
use std::{
    collections::BTreeMap,
    io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    time::Duration,
};

#[path = "watch/events.rs"]
mod events;

const WAIT: Duration = Duration::from_secs(10);

pub(super) struct Subscription {
    provider: Provider,
    roots: Vec<PathBuf>,
    watcher: RecommendedWatcher,
    registered: BTreeMap<PathBuf, RecursiveMode>,
    changes: Receiver<()>,
    sender: SyncSender<()>,
    renew: Arc<AtomicBool>,
}

pub(super) struct Push {
    stop: Arc<AtomicBool>,
    wake: SyncSender<()>,
}

impl Push {
    pub(super) fn start(
        mut subscription: Subscription,
        mut notify: impl FnMut(bool) -> io::Result<()> + Send + 'static,
    ) -> io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let wake = subscription.sender.clone();
        let stopped = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("connector-watch".into())
            .spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    if let Ok(changed) = subscription.wait() {
                        if changed && !stopped.load(Ordering::Acquire) && notify(true).is_err() {
                            break;
                        }
                    } else {
                        let _ = notify(false);
                        break;
                    }
                }
            })?;
        Ok(Self { stop, wake })
    }
}

impl Drop for Push {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.wake.try_send(());
    }
}

impl Subscription {
    pub(super) fn start(provider: Provider, configured: &[PathBuf]) -> io::Result<Self> {
        let cwd = std::env::current_dir()?;
        let roots: Vec<_> = watch_roots(provider, configured)
            .into_iter()
            .map(|path| cwd.join(path))
            .collect();
        let (sender, changes) = mpsc::sync_channel(1);
        let renew = Arc::new(AtomicBool::new(false));
        let registered = registrations(&roots)?;
        let watcher = attach(
            provider,
            roots.clone(),
            &registered,
            sender.clone(),
            renew.clone(),
        )?;
        Ok(Self {
            provider,
            roots,
            watcher,
            registered,
            changes,
            sender,
            renew,
        })
    }

    pub(super) fn wait(&mut self) -> io::Result<bool> {
        let changed = match self.changes.recv_timeout(WAIT) {
            Ok(()) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return Err(io::Error::other("watch stopped")),
        };
        // A missing root is watched through its closest existing parent. If
        // it appears, install its own watch before returning to the host.
        self.register().map(|registered| registered || changed)
    }

    fn register(&mut self) -> io::Result<bool> {
        let next = registrations(&self.roots)?;
        if !self.renew.swap(false, Ordering::AcqRel) && next == self.registered {
            return Ok(false);
        }
        let replacement = attach(
            self.provider,
            self.roots.clone(),
            &next,
            self.sender.clone(),
            self.renew.clone(),
        )?;
        drop(std::mem::replace(&mut self.watcher, replacement));
        self.registered = next;
        Ok(true)
    }
}

fn attach(
    provider: Provider,
    roots: Vec<PathBuf>,
    registered: &BTreeMap<PathBuf, RecursiveMode>,
    sender: SyncSender<()>,
    renew: Arc<AtomicBool>,
) -> io::Result<RecommendedWatcher> {
    let matches_history = if provider == Provider::Custom {
        events::inbox_changed
    } else {
        events::history_changed
    };
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
        if result.as_ref().map_or(true, |event| {
            event.need_rescan()
                || (matches!(
                    event.kind,
                    EventKind::Create(_)
                        | EventKind::Remove(_)
                        | EventKind::Modify(ModifyKind::Name(_))
                ) && event
                    .paths
                    .iter()
                    .any(|path| roots.iter().any(|root| root.starts_with(path))))
        }) {
            renew.store(true, Ordering::Release);
        }
        if result
            .as_ref()
            .map_or(true, |event| matches_history(&roots, event))
        {
            let _ = sender.try_send(());
        }
    })
    .map_err(io::Error::other)?;
    for (path, &mode) in registered {
        watcher.watch(path, mode).map_err(io::Error::other)?;
    }
    Ok(watcher)
}

fn registrations(roots: &[PathBuf]) -> io::Result<BTreeMap<PathBuf, RecursiveMode>> {
    let mut paths = BTreeMap::new();
    for root in roots {
        if root.is_dir() {
            paths.insert(root.clone(), RecursiveMode::Recursive);
        }
        let parent = root.parent().unwrap_or(root);
        let existing = parent
            .ancestors()
            .find(|path| path.is_dir())
            .ok_or_else(|| io::Error::other("watch path has no existing parent"))?;
        paths
            .entry(existing.to_path_buf())
            .or_insert(RecursiveMode::NonRecursive);
    }
    Ok(paths)
}

fn watch_roots(provider: Provider, configured: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for path in configured {
        if provider == Provider::Codex
            && path
                .file_name()
                .is_some_and(|name| name == "thread_history_1.sqlite")
        {
            roots.push(path.with_file_name("state_5.sqlite"));
        }
        if provider == Provider::Copilot {
            let global = if path.file_name().is_some_and(|name| name == "state.vscdb") {
                if let Some(parent) = path.parent() {
                    roots.push(parent.into());
                }
                path.parent()
            } else {
                Some(path.as_path())
            };
            if let Some(global) =
                global.filter(|path| path.file_name().is_some_and(|name| name == "globalStorage"))
                && let Some(user) = global.parent()
            {
                roots.push(user.join("workspaceStorage/no-workspace/chatSessions"));
            }
        }
        roots.push(path.clone());
    }
    roots
}

#[test]
fn watch_roots_include_native_database_dependencies_and_migration_paths() {
    let codex = PathBuf::from("codex/thread_history_1.sqlite");
    let roots = watch_roots(Provider::Codex, &[codex]);
    assert!(roots.contains(&PathBuf::from("codex/state_5.sqlite")));

    let global = PathBuf::from("user/globalStorage");
    for configured in [global.join("state.vscdb"), global.clone()] {
        let roots = watch_roots(Provider::Copilot, &[configured]);
        assert!(roots.contains(&global));
        assert!(roots.contains(&PathBuf::from(
            "user/workspaceStorage/no-workspace/chatSessions"
        )));
    }
}
