//! Connector ownership for the elected index watcher.
use super::{Process, manifest::Connector, stalled};
use crate::AppError;
use mash_model::platform::connector::Mounts;
use std::{path::PathBuf, sync::Arc, time::Instant};
use tokio::sync::{Mutex, OwnedMutexGuard, mpsc::Sender};
mod restart;

#[derive(Clone, PartialEq, Eq)]
pub struct Spec {
    pub connector: Connector,
    pub roots: Vec<PathBuf>,
    pub authoritative: bool,
    pub generation: u32,
}

type Slot = Arc<Mutex<Worker>>;

#[derive(Default)]
struct Worker {
    process: Option<Process>,
    mounts: Option<Mounts>,
    restarts: restart::Restarts,
}

#[derive(Clone)]
pub struct Pool {
    slots: Vec<(Spec, Slot)>,
    dirty: Sender<()>,
}

tokio::task_local! {
    static ACTIVE: Pool;
}

impl Pool {
    pub fn new(dirty: Sender<()>) -> Self {
        Self {
            slots: Vec::new(),
            dirty,
        }
    }

    pub fn replace(&mut self, plan: Vec<Spec>) {
        let mut previous = std::mem::take(&mut self.slots);
        for spec in plan {
            let slot = previous
                .iter()
                .position(|(existing, _)| existing == &spec)
                .map_or_else(
                    || Arc::new(Mutex::new(Worker::default())),
                    |index| previous.swap_remove(index).1,
                );
            self.slots.push((spec, slot));
        }
    }

    pub async fn during<T>(&self, pass: impl Future<Output = T>) -> T {
        ACTIVE.scope(self.clone(), pass).await
    }
}

pub(crate) struct Lease {
    pub(crate) process: Process,
    slot: Option<OwnedMutexGuard<Worker>>,
}

impl Lease {
    pub(crate) async fn open(
        connector: &Connector,
        roots: Vec<PathBuf>,
        authoritative: bool,
    ) -> Result<Self, AppError> {
        let mounts = connector.mounts(&roots).await?;
        let pooled = ACTIVE
            .try_with(|pool| {
                pool.slots
                    .iter()
                    .find(|(spec, _)| {
                        &spec.connector == connector
                            && spec.roots == roots
                            && spec.authoritative == authoritative
                    })
                    .map(|(_, slot)| (Arc::clone(slot), pool.dirty.clone()))
            })
            .ok()
            .flatten();
        let (process, slot) = if let Some((slot, dirty)) = pooled {
            let mut slot = slot.lock_owned().await;
            if slot.mounts.as_ref() != Some(&mounts) {
                slot.process = None;
                slot.restarts = restart::Restarts::default();
                slot.mounts = Some(mounts.clone());
            }
            if let Some(mut process) = slot.process.take() {
                if let Some(reason) = process.stopped() {
                    slot.restarts.failed(Instant::now(), &reason);
                } else {
                    return Ok(Self {
                        process,
                        slot: Some(slot),
                    });
                }
            }
            slot.restarts.ready(Instant::now())?;
            let started = start_watching(connector, roots, authoritative, mounts, dirty).await;
            let process = started.inspect_err(|error| {
                slot.restarts.failed(Instant::now(), &error.error.message);
            })?;
            (process, Some(slot))
        } else {
            (connector.start(roots, authoritative, mounts).await?, None)
        };
        Ok(Self { process, slot })
    }

    pub(crate) async fn finish(self) -> Result<(), AppError> {
        if let Some(mut slot) = self.slot {
            slot.process = Some(self.process);
            Ok(())
        } else {
            self.process.stop().await
        }
    }

    pub(crate) fn retain_subscription(self) {
        if let Some(mut slot) = self.slot {
            slot.process = Some(self.process);
        }
    }

    pub(crate) fn failed(self, error: &AppError) {
        if let Some(mut slot) = self.slot {
            slot.restarts.failed(Instant::now(), &error.error.message);
        }
    }
}

async fn start_watching(
    connector: &Connector,
    roots: Vec<PathBuf>,
    authoritative: bool,
    mounts: Mounts,
    dirty: Sender<()>,
) -> Result<Process, AppError> {
    let mut process = connector.start(roots, authoritative, mounts).await?;
    tokio::time::timeout(super::STARTUP, process.subscribe(dirty))
        .await
        .map_err(|_| stalled())??;
    Ok(process)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use mash_ingest::connector::{self, Event};
    use std::{fs, os::unix::fs::PermissionsExt, time::Duration};

    #[tokio::test]
    async fn a_connector_that_exits_during_startup_enters_backoff() {
        let package = tempfile::tempdir().unwrap();
        let path = package.path();
        fs::write(
            path.join("connectors.toml"),
            "protocol = 1\n[[connectors]]\nid = 'test'\nexecutable = 'reader'\n",
        )
        .unwrap();
        let reader = path.join("reader");
        fs::write(&reader, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&reader, fs::Permissions::from_mode(0o700)).unwrap();
        let spec = Spec {
            connector: super::super::manifest::configured("test", path).unwrap(),
            roots: vec![path.to_owned()],
            authoritative: true,
            generation: 0,
        };
        let (dirty, _changes) = tokio::sync::mpsc::channel(1);
        let mut pool = Pool::new(dirty);
        pool.replace(vec![spec.clone()]);
        let launch = Instant::now();
        assert!(
            pool.during(Lease::open(&spec.connector, spec.roots.clone(), true))
                .await
                .is_err()
        );
        let mut worker = pool.slots[0].1.lock().await;
        assert!(worker.process.is_none());
        let error = worker.restarts.ready(launch).unwrap_err();
        assert!(error.error.retryable);
    }

    #[tokio::test]
    async fn a_notifying_connector_is_reused_and_removed_with_its_spec() {
        let package = tempfile::tempdir().unwrap();
        let path = package.path();
        fs::write(
            path.join("connectors.toml"),
            "protocol = 1\n[[connectors]]\nid = 'test'\nexecutable = 'reader'\n",
        )
        .unwrap();
        let reader = path.join("reader");
        fs::write(
            &reader,
            "#!/bin/sh\nbase=$(dirname \"$0\")\necho launch >>\"$base/launches\"\ncat \"$base/frames\"\ncat >/dev/null\n",
        ).unwrap();
        fs::set_permissions(&reader, fs::Permissions::from_mode(0o700)).unwrap();
        let mut frames = fs::File::create(path.join("frames")).unwrap();
        let mut buffer = Vec::new();
        for event in [
            Event::Hello {
                version: connector::VERSION,
                watch: true,
                watch_push: true,
                read_batch: false,
                read_current: false,
                parse_cache: false,
            },
            Event::Configured {},
            Event::Watching {},
            Event::Changed {},
            Event::ScanFinished {
                request_id: 1,
                complete: true,
            },
            Event::Changed {},
            Event::ScanFinished {
                request_id: 2,
                complete: true,
            },
        ] {
            connector::send(&mut frames, &mut buffer, &event).unwrap();
        }
        let spec = Spec {
            connector: super::super::manifest::configured("test", path).unwrap(),
            roots: vec![path.to_owned()],
            authoritative: true,
            generation: 0,
        };
        let (dirty, mut changes) = tokio::sync::mpsc::channel(1);
        let mut pool = Pool::new(dirty);
        for _ in 0..2 {
            pool.replace(vec![spec.clone()]);
            pool.during(async {
                let mut lease = Lease::open(&spec.connector, spec.roots.clone(), true)
                    .await
                    .unwrap();
                assert!(lease.process.scan(None).await.unwrap().complete);
                lease.finish().await.unwrap();
            })
            .await;
        }
        assert_eq!(
            fs::read_to_string(path.join("launches")).unwrap(),
            "launch\n"
        );
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), changes.recv())
                .await
                .unwrap(),
            Some(())
        );
        let worker = Arc::downgrade(&pool.slots[0].1);
        pool.replace(vec![Spec {
            generation: 1,
            ..spec.clone()
        }]);
        assert!(worker.upgrade().is_none());
        let worker = Arc::downgrade(&pool.slots[0].1);
        let replacement = path.join("replacement");
        fs::write(&replacement, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&replacement, fs::Permissions::from_mode(0o700)).unwrap();
        fs::rename(replacement, reader).unwrap();
        pool.replace(vec![Spec {
            connector: super::super::manifest::configured("test", path).unwrap(),
            generation: 1,
            ..spec
        }]);
        assert!(worker.upgrade().is_none());
        let worker = Arc::downgrade(&pool.slots[0].1);
        pool.replace(Vec::new());
        assert!(worker.upgrade().is_none());
    }
}
