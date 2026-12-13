//! Derive queryable invocation measurements in the history-write transaction.
use super::database;
use super::derived::Table;
use crate::{AppError, provider::Provider, redaction::Policy, shared::server::Identity};
use futures_util::TryStreamExt;
use mash_silver::tool_activity::{DurationStatus, Entry, PairingStatus, ToolCall};
use sqlx::{FromRow, PgConnection, types::Json};
use std::collections::{HashMap, HashSet};

/// An endpoint message's timestamp and turn.
type Endpoint = (Option<i64>, Option<String>);

#[derive(FromRow)]
struct Message {
    id: String,
    chat_id: String,
    turn_id: Option<String>,
    ordinal: i64,
    context_parent: Option<String>,
    created_at: Option<i64>,
    #[sqlx(try_from = "super::value::Utf8")]
    content: String,
    tools: Json<crate::tools::Activity>,
}

/// One chat's messages with their tool payloads, in order. Archive import runs
/// this for every chat inside one transaction, as it does `turns::MESSAGES`.
pub(super) const MESSAGES: &str =
    "SELECT id,chat_id,turn_id,ordinal,context_parent,created_at,content,tools FROM mash.message_details
     WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY ordinal";

pub(super) async fn derive(
    connection: &mut PgConnection,
    identity: &Identity,
    chat_id: &str,
    provider: Provider,
) -> Result<(), AppError> {
    let entries = read(connection, identity, chat_id, provider).await?;
    let (rows, endpoints) = crate::blocking(move || {
        let trees: HashSet<_> = entries
            .iter()
            .filter(|entry| entry.parent.is_some())
            .map(|entry| entry.chat_id.clone())
            .collect();
        let rows = mash_silver::tool_activity::rows("", &entries, &trees)?;
        // Each row keeps its endpoint messages' own time and turn, which
        // decide whether an analytical selection holds that endpoint.
        let endpoints: HashMap<String, Endpoint> = entries
            .into_iter()
            .map(|entry| (entry.id, (entry.created_at, entry.turn_id)))
            .collect();
        Ok::<_, AppError>((rows, endpoints))
    })
    .await?;
    let wanted = rows
        .into_iter()
        .map(|row| {
            let endpoint = |id: &Option<String>| {
                id.as_ref()
                    .and_then(|id| endpoints.get(id))
                    .cloned()
                    .unwrap_or_default()
            };
            let (call, result) = (
                endpoint(&row.call_message_id),
                endpoint(&row.result_message_id),
            );
            Wanted::new(row, call, result)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let wanted = wanted
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| AppError::internal("could not encode a tool row"))?;
    super::derived::write(connection, identity, Table::ToolActivity, chat_id, wanted).await?;
    Ok(())
}

async fn read(
    connection: &mut PgConnection,
    identity: &Identity,
    chat_id: &str,
    provider: Provider,
) -> Result<Vec<Entry>, AppError> {
    let mut stream = sqlx::query_as::<_, Message>(MESSAGES)
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat_id)
        .fetch(connection);
    let mut entries = Vec::new();
    while let Some(message) = stream.try_next().await.map_err(database)? {
        let mut activity = message.tools.0;
        let restored = if provider == Provider::Codex && !activity.is_empty() {
            mash_silver::codex_store::items::restore_execution(&message.content, &mut activity)
        } else {
            None
        };
        activity.validate()?;
        activity.map_strings(|text| super::value::analytical(&Policy::ON.text(text)));
        activity.model = None;
        for call in &mut activity.tool_calls {
            call.input = None;
        }
        entries.push(Entry {
            id: message.id,
            chat_id: message.chat_id,
            turn_id: message.turn_id,
            ordinal: message.ordinal,
            parent: message.context_parent,
            created_at: message.created_at,
            activity,
            kind: restored.as_ref().map(|value| value.kind.to_owned()),
            result_name: restored
                .and_then(|value| value.result_name)
                .map(|name| super::value::analytical(&Policy::ON.text(&name))),
        });
    }
    Ok(entries)
}

/// One derived row, in the order of `derived::Table::ToolActivity`'s columns.
#[derive(serde::Serialize)]
struct Wanted {
    id: String,
    chat_id: String,
    turn_id: Option<String>,
    call_id: Option<String>,
    tool_name: Option<String>,
    tool_kind: Option<String>,
    call_message_id: Option<String>,
    result_message_id: Option<String>,
    status: Option<String>,
    duration_ms: Option<u64>,
    started_at: Option<i64>,
    completed_at: Option<i64>,
    duration_source: Option<&'static str>,
    duration_message_id: Option<String>,
    pairing_status: &'static str,
    duration_status: &'static str,
    call_execution: Option<serde_json::Value>,
    result_execution: Option<serde_json::Value>,
    call_created_at: Option<i64>,
    call_turn_id: Option<String>,
    result_created_at: Option<i64>,
    result_turn_id: Option<String>,
}

impl Wanted {
    fn new(row: ToolCall, call: Endpoint, result: Endpoint) -> Result<Self, AppError> {
        let execution = |value: Option<crate::tools::Execution>| {
            value
                .map(serde_json::to_value)
                .transpose()
                .map_err(|_| AppError::internal("could not encode a tool execution"))
        };
        Ok(Self {
            id: row.id,
            chat_id: row.chat_id,
            turn_id: row.turn_id,
            call_id: row.call_id,
            tool_name: row.tool_name,
            tool_kind: row.tool_kind,
            call_message_id: row.call_message_id,
            result_message_id: row.result_message_id,
            status: row.status,
            duration_ms: row.duration_ms,
            started_at: row.started_at,
            completed_at: row.completed_at,
            duration_source: row.duration_source.map(|source| match source {
                crate::tools::DurationSource::Provider => "provider",
                crate::tools::DurationSource::ExecutionBoundaries => "execution_boundaries",
                crate::tools::DurationSource::MessageBoundaries => "message_boundaries",
            }),
            duration_message_id: row.duration_message_id,
            pairing_status: match row.pairing_status {
                PairingStatus::Paired => "paired",
                PairingStatus::CallOnly => "call_only",
                PairingStatus::ResultOnly => "result_only",
                PairingStatus::Ambiguous => "ambiguous",
            },
            duration_status: match row.duration_status {
                DurationStatus::Measured => "measured",
                DurationStatus::Derived => "derived",
                DurationStatus::Missing => "missing",
                DurationStatus::Ambiguous => "ambiguous",
            },
            call_execution: execution(row.call_execution)?,
            result_execution: execution(row.result_execution)?,
            call_created_at: call.0,
            call_turn_id: call.1,
            result_created_at: result.0,
            result_turn_id: result.1,
        })
    }
}
