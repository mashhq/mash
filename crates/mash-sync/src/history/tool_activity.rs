//! Derive queryable invocation measurements in the history-write transaction.
use super::database;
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
    sqlx::query("DELETE FROM mash.tool_activity WHERE group_id=$1 AND node_id=$2 AND chat_id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat_id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    for row in rows {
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
        insert(connection, identity, row, call, result).await?;
    }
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

async fn insert(
    connection: &mut PgConnection,
    identity: &Identity,
    row: ToolCall,
    call: Endpoint,
    result: Endpoint,
) -> Result<(), AppError> {
    let pairing = match row.pairing_status {
        PairingStatus::Paired => "paired",
        PairingStatus::CallOnly => "call_only",
        PairingStatus::ResultOnly => "result_only",
        PairingStatus::Ambiguous => "ambiguous",
    };
    let duration = match row.duration_status {
        DurationStatus::Measured => "measured",
        DurationStatus::Derived => "derived",
        DurationStatus::Missing => "missing",
        DurationStatus::Ambiguous => "ambiguous",
    };
    let origin = row.duration_source.map(|source| match source {
        crate::tools::DurationSource::Provider => "provider",
        crate::tools::DurationSource::ExecutionBoundaries => "execution_boundaries",
        crate::tools::DurationSource::MessageBoundaries => "message_boundaries",
    });
    sqlx::query("INSERT INTO mash.tool_activity
        (group_id,node_id,id,chat_id,turn_id,call_id,tool_name,tool_kind,call_message_id,
         result_message_id,status,duration_ms,started_at,completed_at,duration_source,
         duration_message_id,pairing_status,duration_status,call_execution,result_execution,
         call_created_at,call_turn_id,result_created_at,result_turn_id)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12::text::numeric,$13,$14,$15,$16,$17,$18,$19,$20,
               $21,$22,$23,$24)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(row.id).bind(row.chat_id)
        .bind(row.turn_id).bind(row.call_id).bind(row.tool_name).bind(row.tool_kind)
        .bind(row.call_message_id).bind(row.result_message_id).bind(row.status)
        .bind(row.duration_ms.map(|value| value.to_string()))
        .bind(row.started_at).bind(row.completed_at).bind(origin)
        .bind(row.duration_message_id).bind(pairing).bind(duration)
        .bind(row.call_execution.map(Json)).bind(row.result_execution.map(Json))
        .bind(call.0).bind(call.1).bind(result.0).bind(result.1)
        .execute(connection).await.map_err(database)?;
    Ok(())
}
