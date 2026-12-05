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
        let mut status = Status {
            pending_commands: 0,
            pending_sources: 0,
            acknowledged: state.acknowledged,
            history_revision: state.history_revision,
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
