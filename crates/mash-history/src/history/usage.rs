//! The service's usage log: one event for each history read it answered,
//! kept beside history in its own table, never part of it. Nothing here is
//! exported, searched or replayed, and the answered read never waits for it.
//!
//! What it keeps is bounded: an event names at most [`MAX_REFERENCES`]
//! chats, messages or memories, and its parameters at most
//! [`MAX_PARAMETER_BYTES`]. Events leave the log three ways: by age
//! ([`HistoryStore::prune_usage`]), with the chat or memory they named when
//! that is forgotten, and all at once when a person clears the log.
use super::{HistoryStore, database};
use crate::AppError;
use mash_model::caller::Kind;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

mod client;

#[cfg(test)]
mod tests;

/// The most references one event keeps.
pub const MAX_REFERENCES: usize = 50;
/// The largest parameters one event keeps; larger ones are summarized.
pub const MAX_PARAMETER_BYTES: usize = 4096;
/// The longest query text one event keeps, in bytes.
pub const MAX_QUERY_BYTES: usize = 4096;

/// The read an event records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    Search,
    View,
    ReadChat,
    ListChats,
    ListRecords,
    GetRecord,
    RecallRecords,
    /// Builder measures and aggregates.
    AnalyticsMeasures,
    /// SQL over the analytical relations.
    AnalyticsQuery,
    /// The scoped history reports and reflections take their facts from.
    AnalyticsSource,
    /// A question answered by a plan of steps, as the asking machine
    /// reported it: the steps, time and model cost.
    Question,
    /// The person said an answer was wrong.
    QuestionFeedback,
}

impl Operation {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Search => "search",
            Self::View => "view",
            Self::ReadChat => "read_chat",
            Self::ListChats => "list_chats",
            Self::ListRecords => "list_records",
            Self::GetRecord => "get_record",
            Self::RecallRecords => "recall_records",
            Self::AnalyticsMeasures => "analytics_measures",
            Self::AnalyticsQuery => "analytics_query",
            Self::AnalyticsSource => "analytics_source",
            Self::Question => "question",
            Self::QuestionFeedback => "question_feedback",
        }
    }
}

/// How the read ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Error,
}

/// Which search list returned a candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    Lexical,
    Semantic,
}

/// A chat, message or memory an event named, on the machine that holds it.
/// `rank` is its place in the answer, from 0; a reference the request named
/// itself, such as the chat a memory list was filtered by, has none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    pub node: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Via>,
}

/// One answered read, as the machine `node_id` of group `group_id` asked it.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub group_id: String,
    pub node_id: String,
    /// When the read started, in milliseconds since the Unix epoch.
    pub at_ms: i64,
    pub operation: Operation,
    pub caller: Option<Kind>,
    pub client: Option<String>,
    pub client_version: Option<String>,
    /// The asking machine's Mash release, from its protocol header.
    pub mash_version: Option<String>,
    pub caller_session: Option<String>,
    /// The local call that made this request, from its optional header.
    pub call_id: Option<String>,
    /// The words searched or filtered by, masked like displayed history.
    pub query: Option<String>,
    /// The rest of the request, without its text or vectors.
    pub parameters: serde_json::Value,
    pub outcome: Outcome,
    pub error_kind: Option<String>,
    /// How many items the answer held, including any not referenced.
    pub result_count: Option<u64>,
    pub results: Vec<Reference>,
    pub latency_ms: u64,
}

impl Event {
    /// Hold the event to its bounds: references, parameters and query text.
    fn bounded(&self) -> (Option<String>, serde_json::Value, &[Reference]) {
        let query = self.query.as_deref().map(|query| {
            let mut end = query.len().min(MAX_QUERY_BYTES);
            while !query.is_char_boundary(end) {
                end -= 1;
            }
            query[..end].to_owned()
        });
        let size = serde_json::to_vec(&self.parameters).map_or(usize::MAX, |bytes| bytes.len());
        let parameters = if size <= MAX_PARAMETER_BYTES {
            self.parameters.clone()
        } else {
            serde_json::json!({ "omitted_bytes": size })
        };
        let results = &self.results[..self.results.len().min(MAX_REFERENCES)];
        (query, parameters, results)
    }
}

/// Whether an event (`e`) names a chat that is forgotten or a memory that is,
/// or was made from a forgotten chat whose ID is its agent's session ID.
macro_rules! names_forgotten {
    () => {
        "EXISTS (SELECT 1 FROM jsonb_array_elements(e.results) r
    WHERE EXISTS (SELECT 1 FROM mash.tombstones t WHERE t.group_id=e.group_id
                    AND t.node_id=r->>'node' AND t.chat_id=r->>'chat')
       OR EXISTS (SELECT 1 FROM mash.records x WHERE x.group_id=e.group_id
                    AND x.node_id=r->>'node' AND x.id=r->>'record' AND x.forgotten))
    OR EXISTS (SELECT 1 FROM mash.tombstones t WHERE t.group_id=e.group_id
                AND t.node_id=e.node_id AND t.chat_id=e.caller_session)"
    };
}

impl HistoryStore {
    /// Keep `events`. An event from a machine this database has never
    /// admitted is dropped, and so is one naming a chat or memory forgotten
    /// while it waited. Returns how many were kept.
    pub async fn record_usage(&self, events: &[Event]) -> Result<u64, AppError> {
        if events.is_empty() {
            return Ok(0);
        }
        let mut transaction = self.pool.begin().await.map_err(database)?;
        let groups: std::collections::BTreeSet<&str> =
            events.iter().map(|event| event.group_id.as_str()).collect();
        // Take the group locks, in order, before inserting. A forget deletes
        // the events naming its chat or memory under its group's lock, held
        // through its commit, so either it sees these once they commit or
        // the delete below sees its tombstone. The machine lock no longer
        // orders them: an insert's foreign-key check does not wait for it.
        // Taking these after the inserts would also hold their key locks on
        // the machine rows while waiting for a retirement, which deletes a
        // machine's row after taking its group lock.
        for group in &groups {
            super::projects::lookup::lock(&mut transaction, group).await?;
        }
        let mut kept = Vec::with_capacity(events.len());
        for event in events {
            let (query, parameters, results) = event.bounded();
            let id: Option<i64> = sqlx::query_scalar(
                "INSERT INTO mash.usage_events(group_id,node_id,occurred_at,operation,caller,client,
                     client_version,mash_version,caller_session,query,parameters,outcome,error_kind,
                     result_count,results,latency_ms,call_id)
                 SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17
                 WHERE EXISTS (SELECT 1 FROM mash.machines WHERE group_id=$1 AND node_id=$2)
                 RETURNING id",
            )
            .bind(&event.group_id)
            .bind(&event.node_id)
            .bind(event.at_ms)
            .bind(event.operation.as_str())
            .bind(event.caller.as_ref().map(Kind::as_str))
            .bind(&event.client)
            .bind(&event.client_version)
            .bind(&event.mash_version)
            .bind(&event.caller_session)
            .bind(query)
            .bind(sqlx::types::Json(parameters))
            .bind(match event.outcome {
                Outcome::Ok => "ok",
                Outcome::Error => "error",
            })
            .bind(&event.error_kind)
            .bind(event.result_count.map(|count| i64::try_from(count).unwrap_or(i64::MAX)))
            .bind(sqlx::types::Json(results))
            .bind(i64::try_from(event.latency_ms).unwrap_or(i64::MAX))
            .bind(&event.call_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(database)?;
            kept.extend(id);
        }
        // A forget that committed while these waited for the group lock has
        // already run its delete; the events it could not see go here instead.
        let dropped = sqlx::query(concat!(
            "DELETE FROM mash.usage_events e WHERE e.id=ANY($1) AND ",
            names_forgotten!()
        ))
        .bind(&kept)
        .execute(&mut *transaction)
        .await
        .map_err(database)?
        .rows_affected();
        for group in groups {
            super::projects::lookup::usage(&mut transaction, group, &kept).await?;
        }
        transaction.commit().await.map_err(database)?;
        Ok((kept.len() as u64).saturating_sub(dropped))
    }

    /// Delete up to `batch` events older than `before_ms`, and up to `batch`
    /// that name a forgotten chat or memory (a forget racing an event's
    /// write). Returns how many went; the caller repeats while it is `batch`.
    pub async fn prune_usage(&self, before_ms: i64, batch: i64) -> Result<u64, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        // Select without row locks, then take group locks in order before
        // deleting. Retirement holds the group lock before cascading these
        // rows; deleting first would invert those locks.
        let aged: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id,group_id FROM mash.usage_events WHERE occurred_at<$1 LIMIT $2",
        )
        .bind(before_ms)
        .bind(batch)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database)?;
        let forgotten: Vec<(i64, String)> = sqlx::query_as(concat!(
            "SELECT id,group_id FROM mash.usage_events e WHERE ",
            names_forgotten!(),
            " LIMIT $1"
        ))
        .bind(batch)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database)?;
        let groups: std::collections::BTreeSet<&str> = aged
            .iter()
            .chain(&forgotten)
            .map(|(_, group)| group.as_str())
            .collect();
        for group in &groups {
            super::projects::lookup::lock(&mut transaction, group).await?;
        }
        let mut removed = 0;
        for rows in [&aged, &forgotten] {
            let ids: Vec<i64> = rows.iter().map(|(id, _)| *id).collect();
            let count = sqlx::query("DELETE FROM mash.usage_events WHERE id=ANY($1)")
                .bind(ids)
                .execute(&mut *transaction)
                .await
                .map_err(database)?
                .rows_affected();
            removed = removed.max(count);
        }
        for group in groups {
            super::projects::lookup::refresh(&mut transaction, group).await?;
        }
        transaction.commit().await.map_err(database)?;
        Ok(removed)
    }

    /// Delete every event of group `group`, from all its machines.
    pub async fn clear_usage(&self, group: &str) -> Result<u64, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        super::projects::lookup::lock(&mut transaction, group).await?;
        client::advance(&mut transaction, group).await?;
        let removed = sqlx::query("DELETE FROM mash.usage_events WHERE group_id=$1")
            .bind(group)
            .execute(&mut *transaction)
            .await
            .map_err(database)?
            .rows_affected();
        super::projects::lookup::refresh(&mut transaction, group).await?;
        transaction.commit().await.map_err(database)?;
        self.reset_statements().await?;
        Ok(removed)
    }
}

/// Delete every event of the group that named chat `chat` of `machine`, and
/// every event `machine` made from that chat: its agent's session ID is the
/// chat's ID or the session its history recorded. Runs in the forget's
/// transaction, before the chat's row goes.
pub(super) async fn forget_chat(
    connection: &mut PgConnection,
    machine: &crate::shared::server::Identity,
    chat: &str,
) -> Result<(), AppError> {
    let (group, node) = (&machine.group_id, &machine.node_id);
    let named = serde_json::json!([{ "node": node, "chat": chat }]);
    forget_named(connection, group, named).await?;
    sqlx::query(
        "WITH named AS (
             SELECT id,call_id FROM mash.usage_events
             WHERE group_id=$1 AND node_id=$2 AND caller_session IN
                 (SELECT $3::text UNION SELECT source_session FROM mash.chats
                  WHERE group_id=$1 AND node_id=$2 AND id=$3 AND source_session IS NOT NULL)
         )
         DELETE FROM mash.usage_events e WHERE e.group_id=$1 AND e.node_id=$2 AND EXISTS (
             SELECT 1 FROM named n WHERE n.id=e.id OR (
                 e.client_event_id IS NOT NULL AND n.call_id=e.call_id
             )
         )",
    )
    .bind(group)
    .bind(node)
    .bind(chat)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

/// Delete every event of the group that named memory `record` of `node`.
pub(super) async fn forget_record(
    connection: &mut PgConnection,
    group: &str,
    node: &str,
    record: &str,
) -> Result<(), AppError> {
    let named = serde_json::json!([{ "node": node, "record": record }]);
    forget_named(connection, group, named).await
}

async fn forget_named(
    connection: &mut PgConnection,
    group: &str,
    named: serde_json::Value,
) -> Result<(), AppError> {
    super::projects::lookup::lock(connection, group).await?;
    client::advance(connection, group).await?;
    sqlx::query(
        "WITH named AS (
             SELECT id,node_id,call_id FROM mash.usage_events WHERE group_id=$1 AND results @> $2
         )
         DELETE FROM mash.usage_events e WHERE e.group_id=$1 AND EXISTS (
             SELECT 1 FROM named n WHERE n.id=e.id OR (
                 e.client_event_id IS NOT NULL AND n.node_id=e.node_id AND n.call_id=e.call_id
             )
         )",
    )
    .bind(group)
    .bind(sqlx::types::Json(named))
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}
