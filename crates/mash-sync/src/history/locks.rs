//! A machine's record lock: its `mash.record_state` row, which every writer
//! of the machine's records, reviews and record revision locks.
//!
//! It is not the machine lock (`MACHINE_LOCK`), which ingestion holds for as
//! long as it commits a source: minutes for a very large one. A record
//! change reads the chats it cites as committed and writes only record rows,
//! so it does not wait for ingestion, and ingestion, which never reads a
//! record, does not wait for it. The writers that conflict with both take
//! both, the machine lock first: a chat's forget (the records citing the
//! chat go with it), an extraction (its checkpoint names the chat's
//! ingested version), an archive import and a retirement.
//!
//! A chat's derived caches (annotations, chapter notes, corrections, chapter
//! names) take neither: they lock the chat's own row
//! (`annotations::lock_chat`), which ingestion and a forget of that chat
//! update or delete.
//!
//! Lock order: at most one machine lock, the transaction's own machine's,
//! then record locks in machine order, then the group's advisory lock
//! (`projects::lookup::lock`). `protocol/RecordLocks.tla` models a save, an
//! ingestion and a forget of the chat the save cites under these locks.
use super::{HistoryStore, database};
use crate::{AppError, shared::server::Identity};
use sqlx::{PgConnection, Postgres, Transaction};

/// Lock one machine's record state (`$1` group, `$2` machine). `NO KEY
/// UPDATE`, the lock its revision's own update takes.
const RECORD_LOCK: &str =
    "SELECT revision FROM mash.record_state WHERE group_id=$1 AND node_id=$2 FOR NO KEY UPDATE";

impl HistoryStore {
    /// Start a transaction serialized against the other writers of this
    /// machine's records, and of nothing else.
    pub(super) async fn write_records(
        &self,
        identity: &Identity,
    ) -> Result<Transaction<'_, Postgres>, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        lock_records(&mut transaction, identity, Vec::new()).await?;
        Ok(transaction)
    }

    /// `write` that also holds this machine's record lock: for the writers
    /// that change both its history and its records.
    pub(super) async fn write_both(
        &self,
        identity: &Identity,
    ) -> Result<Transaction<'_, Postgres>, AppError> {
        let mut transaction = self.write(identity).await?;
        lock_records(&mut transaction, identity, Vec::new()).await?;
        Ok(transaction)
    }
}

/// Lock the record state of this machine and of `machines`, in machine
/// order, the one order every transaction that takes more than one record
/// lock uses. A machine of the group that is gone is skipped; this one being
/// gone is an error.
pub(super) async fn lock_records(
    connection: &mut PgConnection,
    identity: &Identity,
    mut machines: Vec<String>,
) -> Result<Vec<String>, AppError> {
    machines.push(identity.node_id.clone());
    machines.sort();
    machines.dedup();
    for machine in &machines {
        if !lock_record(connection, &identity.group_id, machine).await?
            && *machine == identity.node_id
        {
            return Err(AppError::configuration(
                "machine is not admitted to this history database",
            ));
        }
    }
    Ok(machines)
}

/// Lock one machine's record state; false when the group has no such machine.
pub(super) async fn lock_record(
    connection: &mut PgConnection,
    group: &str,
    machine: &str,
) -> Result<bool, AppError> {
    let held: Option<i64> = sqlx::query_scalar(RECORD_LOCK)
        .bind(group)
        .bind(machine)
        .fetch_optional(connection)
        .await
        .map_err(database)?;
    Ok(held.is_some())
}
