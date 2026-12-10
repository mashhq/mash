//! Read-only queue inspection, including while an ingestion process holds its lock.
use super::{Job, MAX_STATE_BYTES, State};
use mash_model::{AppError, platform::durable};
use std::path::Path;

#[derive(Debug, Clone, serde::Serialize, schemars::JsonSchema)]
pub struct Status {
    pub pending_commands: u64,
    pub pending_sources: u64,
    pub acknowledged: u64,
    pub history_revision: u64,
    /// Sources this computer last read with an earlier release's rules,
    /// which its next `mash index` reads again whatever their age.
    pub reread_sources: u64,
}

/// Read the durable machine identity without taking writer admission or
/// creating state. Joining must preserve the identity bound to this service.
pub fn instance(directory: &Path, target: &str) -> Result<Option<String>, AppError> {
    let bytes = match durable::read(&directory.join("state.json"), MAX_STATE_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(AppError::io(error)),
    };
    let state: State = serde_json::from_slice(&bytes)
        .map_err(|_| AppError::database_data("invalid upload queue state"))?;
    if state.generation != super::GENERATION {
        // A queue about an earlier history database is replaced when opened.
        return Ok(None);
    }
    if state.target != target {
        return Err(AppError::configuration(
            "upload queue belongs to another server or machine",
        ));
    }
    Ok(Some(state.instance))
}

pub fn inspect(directory: &Path) -> Result<Option<Status>, AppError> {
    let path = directory.join("state.json");
    for _ in 0..3 {
        let before = match durable::read(&path, MAX_STATE_BYTES) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(AppError::io(error)),
        };
        let state: State = serde_json::from_slice(&before)
            .map_err(|_| AppError::database_data("invalid upload queue state"))?;
        if state.generation != super::GENERATION {
            return Ok(None);
        }
        let mut status = Status {
            pending_commands: 0,
            pending_sources: 0,
            acknowledged: state.acknowledged,
            history_revision: state.history_revision,
            reread_sources: state
                .checkpoints
                .values()
                .filter(|stamp| {
                    stamp.interpretation_version != mash_silver::certificate::INTERPRETATION_VERSION
                })
                .count() as u64,
        };
        for job_path in durable::directories(directory).map_err(AppError::io)? {
            if !job_path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("job-"))
            {
                continue;
            }
            let bytes = match durable::read(&job_path.join("job.json"), MAX_STATE_BYTES) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(AppError::io(error)),
            };
            let job: Job = serde_json::from_slice(&bytes)
                .map_err(|_| AppError::database_data("invalid upload queue manifest"))?;
            if job.last > state.acknowledged {
                let first = job.first.max(state.acknowledged.saturating_add(1));
                let count = job
                    .last
                    .checked_sub(first)
                    .and_then(|n| n.checked_add(1))
                    .ok_or_else(|| AppError::database_data("invalid upload queue sequence"))?;
                status.pending_commands = status.pending_commands.saturating_add(count);
                status.pending_sources += u64::from(job.checkpoint.is_some());
            }
        }
        if durable::read(&path, MAX_STATE_BYTES).map_err(AppError::io)? == before {
            return Ok(Some(status));
        }
    }
    Err(AppError::usage(
        "upload queue changed during inspection; refresh its status",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivery_identity_is_read_only_and_bound_to_its_target() {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("missing");
        assert!(instance(&directory, "target").unwrap().is_none());
        assert!(!directory.exists());
        let queue = super::super::Queue::open(&directory, "target").unwrap();
        let before = std::fs::read(directory.join("state.json")).unwrap();
        assert_eq!(
            instance(&directory, "target").unwrap().unwrap(),
            queue.instance()
        );
        assert!(instance(&directory, "other-target").is_err());
        assert_eq!(std::fs::read(directory.join("state.json")).unwrap(), before);
        drop(queue);
        let reopened = super::super::Queue::open(&directory, "target").unwrap();
        assert_eq!(
            instance(&directory, "target").unwrap().unwrap(),
            reopened.instance()
        );
    }

    #[test]
    fn delivery_inspection_reads_pending_commands_without_writer_admission() {
        let dir = tempfile::tempdir().unwrap();
        assert!(inspect(dir.path()).unwrap().is_none());
        let mut queue = super::super::Queue::open(dir.path(), "target").unwrap();
        queue
            .enqueue(
                [Ok(mash_silver::ingestion::Command::FinishScan {
                    scan: "scan".into(),
                    complete: true,
                })],
                None,
            )
            .unwrap();
        let status = inspect(dir.path()).unwrap().unwrap();
        assert_eq!(status.pending_commands, 1);
        assert_eq!(status.acknowledged, 0);
        let upload = queue.front().unwrap().unwrap();
        queue
            .acknowledge(&mash_silver::ingestion::Receipt {
                instance: upload.instance,
                sequence: upload.sequence,
                digest: upload.digest,
                history_revision: 10,
                outcome: mash_silver::ingestion::Outcome::Applied,
            })
            .unwrap();
        let status = inspect(dir.path()).unwrap().unwrap();
        assert_eq!(status.pending_commands, 0);
        assert_eq!(status.acknowledged, 1);
        assert_eq!(status.history_revision, 10);
    }
}
