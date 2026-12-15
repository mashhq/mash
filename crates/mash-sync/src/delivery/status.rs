//! Read-only queue inspection, including while an ingestion process holds its lock.
use super::{GENERATION, legacy, store};
use mash_model::AppError;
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
    if let Some(connection) = store::read_only(directory)?
        && store::holds_queue(&connection)?
    {
        let delivery = store::delivery(&connection)?.ok_or_else(store::invalid)?;
        if delivery.generation != GENERATION {
            // A queue about an earlier history database is replaced when opened.
            return Ok(None);
        }
        if delivery.target != target {
            return Err(AppError::configuration(
                "upload queue belongs to another server or machine",
            ));
        }
        return Ok(Some(delivery.instance));
    }
    legacy::read(directory)?.map_or(Ok(None), |earlier| earlier.instance(target))
}

/// One read of the queue's database: a consistent snapshot even while its
/// owner writes.
pub fn inspect(directory: &Path) -> Result<Option<Status>, AppError> {
    let connection = match store::read_only(directory)? {
        Some(connection) if store::holds_queue(&connection)? => connection,
        _ => return Ok(legacy::read(directory)?.and_then(|earlier| earlier.status())),
    };
    let mut connection = connection;
    let snapshot = connection.transaction().map_err(AppError::database)?;
    let delivery = store::delivery(&snapshot)?.ok_or_else(store::invalid)?;
    if delivery.generation != GENERATION {
        return Ok(None);
    }
    let (commands, sources): (i64, i64) = snapshot
        .query_row(
            "SELECT (SELECT count(*) FROM commands),
                    (SELECT count(*) FROM jobs WHERE checkpoint IS NOT NULL)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(AppError::database)?;
    Ok(Some(Status {
        pending_commands: store::unsigned(commands)?,
        pending_sources: store::unsigned(sources)?,
        acknowledged: delivery.acknowledged,
        history_revision: delivery.history_revision,
        reread_sources: reread(&snapshot)?,
    }))
}

/// Checkpoints read under an earlier version of their agent's
/// interpretation, counted by agent and version in the database.
fn reread(connection: &rusqlite::Connection) -> Result<u64, AppError> {
    let mut statement = connection
        .prepare(
            "SELECT substr(source, 1, instr(source, ':') - 1),
                    json_extract(stamp, '$.interpretation_version'), count(*)
             FROM checkpoints GROUP BY 1, 2",
        )
        .map_err(AppError::database)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(AppError::database)?;
    let mut stale = 0;
    for row in rows {
        let (provider, version, count) = row.map_err(AppError::database)?;
        let current = provider
            .parse::<crate::provider::Provider>()
            .ok()
            .map(mash_silver::certificate::interpretation_version);
        if version.is_none() || version != current.map(i64::from) {
            stale += store::unsigned(count)?;
        }
    }
    Ok(stale)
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
        let database = store::path(&directory);
        let before = std::fs::read(&database).unwrap();
        assert_eq!(
            instance(&directory, "target").unwrap().unwrap(),
            queue.instance()
        );
        assert!(instance(&directory, "other-target").is_err());
        assert_eq!(std::fs::read(&database).unwrap(), before);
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
        assert!(!store::path(dir.path()).exists());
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
