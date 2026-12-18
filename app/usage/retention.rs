//! What the usage log stops keeping: calls older than the configured
//! retention, deleted a bounded batch at a time by the writer, and every call
//! that named a chat or memory `forget` removed on this machine.
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, params};

use crate::AppError;

/// The most calls one pruning pass deletes, so a log that has fallen far
/// behind its retention catches up over several writes without holding the
/// write lock for long.
pub(super) const PRUNE_BATCH: i64 = 500;
/// How long the writer waits between pruning passes once caught up.
pub(super) const PRUNE_EVERY: Duration = Duration::from_hours(1);

fn io(error: &rusqlite::Error) -> AppError {
    AppError::internal(format!("usage log: {error}"))
}

/// Delete up to [`PRUNE_BATCH`] calls that started before `cutoff_ms`, with
/// their results; returns how many calls went.
pub(super) fn prune(connection: &mut Connection, cutoff_ms: i64) -> Result<usize, AppError> {
    let transaction = connection.transaction().map_err(|error| io(&error))?;
    // The same oldest calls both times: the transaction holds the write lock.
    let oldest = "SELECT id FROM call_rows WHERE at_ms < ?1 ORDER BY at_ms, id LIMIT ?2";
    transaction
        .execute(
            &format!("DELETE FROM result_rows WHERE call_id IN ({oldest})"),
            params![cutoff_ms, PRUNE_BATCH],
        )
        .map_err(|error| io(&error))?;
    let deleted = transaction
        .execute(
            &format!("DELETE FROM call_rows WHERE id IN ({oldest})"),
            params![cutoff_ms, PRUNE_BATCH],
        )
        .map_err(|error| io(&error))?;
    transaction.commit().map_err(|error| io(&error))?;
    Ok(deleted)
}

/// What `forget` removed on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Forgotten<'a> {
    /// A chat, by its ID.
    Chat(&'a str),
    /// A memory record, by its ID.
    Record(&'a str),
}

/// Delete every call in the log beside `configuration` that named what was
/// forgotten: in what it returned, anywhere in its arguments, or, for a chat,
/// as the agent session it was made from. Calls this process has queued are
/// written first, so none lands after the deletion. Returns how many calls
/// were deleted; no log means none.
pub fn forget(configuration: &Path, forgotten: Forgotten<'_>) -> Result<u64, AppError> {
    super::flush(Duration::from_secs(2));
    let Some(mut connection) = super::store::existing(&super::path_for(configuration))? else {
        return Ok(0);
    };
    let (id, named) = match forgotten {
        Forgotten::Chat(id) => (
            id,
            "SELECT call_id FROM result_rows WHERE kind = 'chat' AND item_id = ?1
             UNION SELECT call_id FROM result_rows WHERE chat_id = ?1
             UNION SELECT id FROM call_rows WHERE caller_session = ?1",
        ),
        Forgotten::Record(id) => (
            id,
            "SELECT call_id FROM result_rows WHERE kind = 'record' AND item_id = ?1",
        ),
    };
    // An argument names it when one of its values is the ID itself; `instr`
    // skips parsing the arguments of every call that cannot.
    let calls = format!(
        "{named} UNION SELECT id FROM call_rows WHERE instr(arguments, ?1) > 0
         AND EXISTS (SELECT 1 FROM json_tree(call_rows.arguments) WHERE atom = ?1)"
    );
    let transaction = connection
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|error| io(&error))?;
    super::store::note_erasure(&transaction)?;
    transaction
        .execute(
            &format!("CREATE TEMP TABLE forgotten_calls AS {calls}"),
            [id],
        )
        .map_err(|error| io(&error))?;
    transaction
        .execute(
            "DELETE FROM result_rows WHERE call_id IN (SELECT * FROM forgotten_calls)",
            [],
        )
        .map_err(|error| io(&error))?;
    let deleted = transaction
        .execute(
            "DELETE FROM call_rows WHERE id IN (SELECT * FROM forgotten_calls)",
            [],
        )
        .map_err(|error| io(&error))?;
    transaction
        .execute("DROP TABLE forgotten_calls", [])
        .map_err(|error| io(&error))?;
    transaction.commit().map_err(|error| io(&error))?;
    Ok(u64::try_from(deleted).unwrap_or(0))
}
