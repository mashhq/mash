//! A complete, bounded read-only snapshot of canonical silver for analytics.
mod planned;
#[cfg(test)]
mod planned_tests;
pub use planned::{ReadPlan, Table, snapshot_planned, snapshot_planned_on};
#[cfg(test)]
mod metadata_tests;
mod reading;
use mash_silver::tool_activity as tool_rows;
pub use mash_silver::tool_activity::{DurationStatus, PairingStatus, ToolCall};
mod scope;
#[cfg(test)]
mod scope_tests;
mod selection;
#[cfg(test)]
mod tests;
mod types;
pub use scope::SnapshotScope;
pub use selection::{ChatRef, Selection, Text, TurnRef};
pub use types::*;

use crate::{AppError, redaction};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::{Duration, Instant};

const MAX_BYTES: usize = 256 * 1024 * 1024 - 1024;
const MAX_ROWS: usize = 2_000_000;
const TIMEOUT: Duration = Duration::from_secs(30);

/// A snapshot always contains every eligible row, or fails. Output limits must
/// never turn a truncated source into apparently complete analytical totals.
pub fn snapshot(
    database: &Path,
    node: &str,
    policy: redaction::Policy,
) -> Result<Snapshot, AppError> {
    let mut connection = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(AppError::database)?;
    snapshot_on(&mut connection, node, policy)
}

/// Shared-node databases use the identical canonical reader and transaction.
pub fn snapshot_on(
    connection: &mut Connection,
    node: &str,
    policy: redaction::Policy,
) -> Result<Snapshot, AppError> {
    snapshot_with_selection(connection, node, policy, None, None, None)
}

/// Read selected canonical dialogue for analysis. Message content uses silver's
/// dialogue projection, excluding tool envelopes and tool portions of mixed
/// messages. Chat and turn metadata remain complete for reference validation
/// and empty-unit counts.
pub fn snapshot_selected(
    database: &Path,
    node: &str,
    policy: redaction::Policy,
    selection: &Selection,
) -> Result<Snapshot, AppError> {
    let mut connection = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(AppError::database)?;
    snapshot_selected_on(&mut connection, node, policy, selection)
}

pub fn snapshot_selected_on(
    connection: &mut Connection,
    node: &str,
    policy: redaction::Policy,
    selection: &Selection,
) -> Result<Snapshot, AppError> {
    selection.validate()?;
    snapshot_with_selection(connection, node, policy, Some(selection), None, None)
}

pub fn snapshot_scoped(
    database: &Path,
    node: &str,
    policy: redaction::Policy,
    scope: &SnapshotScope,
) -> Result<Snapshot, AppError> {
    scope.validate()?;
    let mut connection = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(AppError::database)?;
    snapshot_with_selection(&mut connection, node, policy, None, Some(scope), None)
}

fn snapshot_with_selection(
    connection: &mut Connection,
    node: &str,
    policy: redaction::Policy,
    selection: Option<&Selection>,
    scope: Option<&SnapshotScope>,
    plan: Option<&ReadPlan>,
) -> Result<Snapshot, AppError> {
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(AppError::database)?;
    connection
        .pragma_update(None, "query_only", true)
        .map_err(AppError::database)?;
    crate::storage::packed::register(connection).map_err(AppError::database)?;
    let started = Instant::now();
    connection
        .progress_handler(10_000, Some(move || started.elapsed() > TIMEOUT))
        .map_err(AppError::database)?;
    let result = read_transaction(connection, node, policy, selection, scope, plan);
    connection
        .progress_handler(0, None::<fn() -> bool>)
        .map_err(AppError::database)?;
    result
}

fn source_metadata(transaction: &Connection, node: &str) -> Result<Source, AppError> {
    let schema_version: i64 = transaction
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(AppError::database)?;
    if schema_version != crate::storage::schema::SCHEMA_VERSION {
        return Err(crate::storage::schema::unsupported(schema_version));
    }
    let id: String = transaction
        .query_row(
            "SELECT instance FROM local_database_identity WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .map_err(AppError::database)?;
    let revision = transaction
        .query_row(
            "SELECT revision FROM silver_state WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .map_err(AppError::database)?;
    let (scans, incomplete): (i64, i64) = transaction
        .query_row(
            "SELECT count(*),coalesce(sum(state<>1),0) FROM silver_scans",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(AppError::database)?;
    let coverage = match (scans, incomplete) {
        (0, _) => Coverage::Unknown,
        (_, 0) => Coverage::Complete,
        _ => Coverage::Partial,
    };
    Ok(Source {
        id,
        node: node.to_owned(),
        revision,
        record_revision: String::new(),
        schema_version,
        coverage,
    })
}

fn read_transaction(
    connection: &mut Connection,
    node: &str,
    policy: redaction::Policy,
    selection: Option<&Selection>,
    scope: Option<&SnapshotScope>,
    plan: Option<&ReadPlan>,
) -> Result<Snapshot, AppError> {
    let transaction = connection.transaction().map_err(AppError::database)?;
    let mut source = source_metadata(&transaction, node)?;
    let id = source.id.clone();
    let mut reader = reading::Reader::new(&transaction, &id, policy);
    if let Some(plan) = plan {
        let snapshot = planned::read(&mut reader, source, plan)?;
        transaction.commit().map_err(AppError::database)?;
        return Ok(snapshot);
    }
    let chats = reader.chats()?;
    let resolved = selection.map(|selection| selection.for_metadata(&chats));
    let resolved_scope = scope.map(|scope| scope.resolved(&chats));
    let excluded_undated_messages = reader.excluded_undated(resolved_scope.as_ref())?;
    let messages = reader.messages(resolved.as_ref(), resolved_scope.as_ref(), true)?;
    let tool_calls = reader.tool_calls()?;
    let selected_messages = scope
        .map(|_| {
            serde_json::to_string(
                &messages
                    .iter()
                    .map(|message| &message.id)
                    .collect::<Vec<_>>(),
            )
        })
        .transpose()
        .map_err(|error| AppError::usage(error.to_string()))?;
    let selected_turns = scope
        .map(|_| {
            serde_json::to_string(
                &messages
                    .iter()
                    .filter_map(|message| message.turn_id.as_ref())
                    .collect::<std::collections::BTreeSet<_>>(),
            )
        })
        .transpose()
        .map_err(|error| AppError::usage(error.to_string()))?;
    let turns = reader.turns(selected_turns.as_deref())?;
    let memories = reader.memories(selected_messages.as_deref())?;
    let evidence = reader.evidence(selected_messages.as_deref())?;
    source.record_revision = digest(&(&memories, &evidence))?;
    let mut snapshot = Snapshot {
        format_version: 1,
        snapshot_id: String::new(),
        sources: vec![source],
        chats,
        messages,
        tool_calls,
        turns,
        memories,
        evidence,
        scope: scope.cloned(),
        excluded_undated_messages,
        loaded_tables: None,
    };
    if scope.is_some() {
        scope::restrict_metadata(&mut snapshot);
    }
    snapshot.snapshot_id = match selection {
        Some(selection) => digest(&(selection, &snapshot))?,
        None => digest(&snapshot)?,
    };
    transaction.commit().map_err(AppError::database)?;
    Ok(snapshot)
}

pub fn digest(value: &impl serde::Serialize) -> Result<String, AppError> {
    let bytes = serde_json::to_vec(value)
        .map_err(|error| AppError::usage(format!("cannot serialize analytics source: {error}")))?;
    if bytes.len() > MAX_BYTES {
        return Err(AppError::usage(
            "analytics source exceeds its complete-snapshot byte limit",
        ));
    }
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

impl Snapshot {
    pub fn merge(snapshots: Vec<Self>) -> Result<Self, AppError> {
        let mut result = Self {
            format_version: 1,
            snapshot_id: String::new(),
            sources: Vec::new(),
            chats: Vec::new(),
            messages: Vec::new(),
            tool_calls: Vec::new(),
            turns: Vec::new(),
            memories: Vec::new(),
            evidence: Vec::new(),
            scope: None,
            excluded_undated_messages: 0,
            loaded_tables: None,
        };
        for snapshot in snapshots {
            result.excluded_undated_messages += snapshot.excluded_undated_messages;
            if result.sources.is_empty() {
                result.scope.clone_from(&snapshot.scope);
                result.loaded_tables.clone_from(&snapshot.loaded_tables);
            } else if result.scope != snapshot.scope
                || result.loaded_tables != snapshot.loaded_tables
            {
                return Err(AppError::usage(
                    "analytics sources have incompatible selections",
                ));
            }
            result.sources.extend(snapshot.sources);
            result.chats.extend(snapshot.chats);
            result.messages.extend(snapshot.messages);
            result.tool_calls.extend(snapshot.tool_calls);
            result.turns.extend(snapshot.turns);
            result.memories.extend(snapshot.memories);
            result.evidence.extend(snapshot.evidence);
            if result.chats.len()
                + result.messages.len()
                + result.tool_calls.len()
                + result.turns.len()
                + result.memories.len()
                + result.evidence.len()
                > MAX_ROWS
            {
                return Err(AppError::usage(
                    "analytics sources exceed the complete-snapshot row limit",
                ));
            }
        }
        result.snapshot_id = digest(&result)?;
        Ok(result)
    }
}
