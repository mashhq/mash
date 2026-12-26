//! The store's shape: which tables it carries and which of the two message
//! layouts a session lives in, plus the parts `OpenCode` 2.4 keeps in their
//! own table. An assistant message's text, reasoning and tool calls were
//! items of its `content` before; they are now rows of `session_part`, in
//! the same shapes, and `content` is empty.
use super::{Budget, Part};
use crate::{AppError, sqlite_source};
use rusqlite::Connection;

pub(super) fn has_table(connection: &Connection, table: &str) -> Result<bool, AppError> {
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1)",
            [table],
            |row| row.get(0),
        )
        .map_err(AppError::database)
}

/// Whether this session's messages live in the current layout: its table
/// exists and holds rows for the session.
pub(super) fn uses_current(connection: &Connection, session: &str) -> Result<bool, AppError> {
    if !has_table(connection, "session_message")? {
        return Ok(false);
    }
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM session_message WHERE session_id=?1)",
            [session],
            |row| row.get(0),
        )
        .map_err(AppError::database)
}

/// Whether this session's messages live in the legacy layout: its tables
/// exist and hold rows for the session. A session with no rows in either
/// layout is an empty chat in whichever layout its database carries, never
/// a reason to read tables that are not there.
pub(super) fn uses_legacy(connection: &Connection, session: &str) -> Result<bool, AppError> {
    if !has_table(connection, "message")? {
        return Ok(false);
    }
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM message WHERE session_id=?1)",
            [session],
            |row| row.get(0),
        )
        .map_err(AppError::database)
}

/// The parts of `message`, in their order.
pub(super) fn parts(
    connection: &Connection,
    message: &str,
    budget: &mut Budget,
) -> Result<Vec<Part>, AppError> {
    let mut statement = connection
        .prepare_cached(
            "SELECT data,length(CAST(data AS BLOB)) AS bytes FROM session_part
             WHERE message_id=?1 ORDER BY ordinal",
        )
        .map_err(AppError::database)?;
    let mut rows = statement.query([message]).map_err(AppError::database)?;
    let mut parts = Vec::new();
    while let Some(row) = rows.next().map_err(AppError::database)? {
        budget.read(row.get("bytes").map_err(AppError::database)?)?;
        parts.push(sqlite_source::bounded_json(row)?);
    }
    Ok(parts)
}
