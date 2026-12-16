//! A chat's working sessions and activity spans, derived in its write
//! transaction from the messages it carries and the tool rows just derived,
//! and written by difference like turns and tool rows.
//!
//! Each derivation's rule has a version, stored on the chat with the rows it
//! made. Chats written before a rule existed, or under an older version, are
//! derived again after the service starts, one per transaction
//! ([`HistoryStore::backfill_activity`]); until then their rows read as
//! missing or stale in the coverage view.
use super::{database, derived::Table, tool_activity::Run};
use crate::{AppError, shared::server::Identity};
use sqlx::PgConnection;
use std::collections::HashMap;

mod backfill;
#[cfg(test)]
mod backfill_tests;
#[cfg(test)]
mod db_tests;
mod rules;
#[cfg(test)]
mod tests;

/// The rule versions this build derives. Raise one when its rule changes:
/// every chat is then derived again in the background.
pub const SESSIONS_VERSION: i32 = 1;
pub const SPANS_VERSION: i32 = 1;
pub const PROGRAMS_VERSION: i32 = 1;

/// Every derived field's current rule version, as the coverage view reads
/// them; references are derived by their own rule (`references.rs`).
const VERSIONS: [(&str, i32); 4] = [
    ("sessions", SESSIONS_VERSION),
    ("activity_spans", SPANS_VERSION),
    ("programs", PROGRAMS_VERSION),
    ("references", 1),
];

/// Record this build's rule versions, so the coverage view calls a chat an
/// older rule derived stale until the background pass derives it again.
pub(super) async fn record_versions(pool: &sqlx::PgPool) -> Result<(), AppError> {
    for (name, version) in VERSIONS {
        sqlx::query("INSERT INTO mash.derivation_versions(name,version) VALUES($1,$2) ON CONFLICT(name) DO UPDATE SET version=excluded.version WHERE mash.derivation_versions.version<>excluded.version")
            .bind(name)
            .bind(version)
            .execute(pool)
            .await
            .map_err(database)?;
    }
    Ok(())
}

pub(super) async fn derive(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    messages: &super::derivation::Inputs,
    turns: &HashMap<String, String>,
    runs: &[Run],
) -> Result<(), AppError> {
    let (sessions, spans) = compute(chat, messages, turns, runs)?;
    write(connection, identity, chat, sessions, spans).await
}

/// The chat's sessions and spans, each as the JSON `derived::write` takes;
/// reads and writes nothing.
pub(super) fn compute(
    chat: &str,
    messages: &super::derivation::Inputs,
    turns: &HashMap<String, String>,
    runs: &[Run],
) -> Result<(Vec<serde_json::Value>, Vec<serde_json::Value>), AppError> {
    let read: Vec<rules::Message<'_>> = messages
        .iter()
        .map(|message| rules::Message {
            id: &message.id,
            ordinal: message.ordinal,
            created_at: message.created_at,
            prompt: message.role == "user"
                && message.origin == "person"
                && !message.projection.trim_matches(' ').is_empty(),
            turn: turns.get(&message.id).map(String::as_str),
        })
        .collect();
    let runs: Vec<rules::Run<'_>> = runs
        .iter()
        .map(|run| rules::Run {
            message: run.message.as_deref(),
            interval: run.interval,
        })
        .collect();
    let sessions = rules::sessions(&read, &runs)
        .into_iter()
        .map(|session| {
            let mut row = serde_json::to_value(session)
                .map_err(|_| AppError::internal("could not encode a session"))?;
            row["chat_id"] = chat.into();
            Ok(row)
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    let spans = rules::spans(&read, &runs)
        .into_iter()
        .map(|span| {
            serde_json::json!({
                "id": format!("{}:{}", span.kind.as_str(), span.started_at),
                "chat_id": chat,
                "kind": span.kind.as_str(),
                "started_at": span.started_at,
                "ended_at": span.ended_at,
                "items": span.items,
            })
        })
        .collect();
    Ok((sessions, spans))
}

/// Write the chat's sessions and spans by difference and mark it derived by
/// this build's rules.
pub(super) async fn write(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    sessions: Vec<serde_json::Value>,
    spans: Vec<serde_json::Value>,
) -> Result<(), AppError> {
    super::derived::write(connection, identity, Table::Sessions, chat, sessions).await?;
    super::derived::write(connection, identity, Table::Spans, chat, spans).await?;
    sqlx::query("UPDATE mash.chats SET sessions_version=$4,spans_version=$5,programs_version=$6 WHERE group_id=$1 AND node_id=$2 AND id=$3 AND (sessions_version,spans_version,programs_version) IS DISTINCT FROM ($4,$5,$6)")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat)
        .bind(SESSIONS_VERSION)
        .bind(SPANS_VERSION)
        .bind(PROGRAMS_VERSION)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}
