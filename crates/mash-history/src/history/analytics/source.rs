//! Bounded canonical selections for numerical analysis and cheap revision checks.
use super::{Catalog, Dataset, Revision, RevisionQuery, SCOPE, SourceQuery, TOOLS, provenance};
use crate::{AppError, history::HistoryStore, shared::server::Identity};
use sqlx::PgConnection;
use std::time::Duration;
mod reading;
use reading::Reader;
const SELECTED: &str = include_str!("source/selected.sql");

const CHATS: &str = "SELECT source_id,id,agent,title,project,repository,
 (extract(epoch FROM started_at)*1000)::bigint AS started_at,
 (extract(epoch FROM updated_at)*1000)::bigint AS updated_at,is_subagent,started,started_via,project_key,project_name
 FROM mash_query_candidate_chats ORDER BY source_id,id";

impl HistoryStore {
    pub async fn analytics_revision(
        &self,
        identity: &Identity,
        allowed: &[String],
        request: &RevisionQuery,
    ) -> Result<Revision, AppError> {
        let context = context(allowed, request.nodes.as_deref(), None)?;
        tokio::time::timeout(Duration::from_secs(10), async {
            let mut session = self
                .analytics_session(
                    &identity.group_id,
                    request.nodes.as_deref().unwrap_or(allowed),
                    10_000,
                )
                .await?;
            let transaction = session.connection();
            let revision = provenance::revision(transaction, &identity.group_id, &context).await?;
            session.finish().await?;
            Ok(revision)
        })
        .await
        .map_err(|_| AppError::usage("history revision check exceeded its time limit"))?
    }

    pub async fn analytics_catalog(
        &self,
        identity: &Identity,
        allowed: &[String],
        request: &RevisionQuery,
    ) -> Result<Catalog, AppError> {
        let context = context(allowed, request.nodes.as_deref(), None)?;
        tokio::time::timeout(Duration::from_secs(30), async {
            let mut session = self
                .analytics_session(
                    &identity.group_id,
                    request.nodes.as_deref().unwrap_or(allowed),
                    30_000,
                )
                .await?;
            let transaction = session.connection();
            let revision = provenance::revision(transaction, &identity.group_id, &context).await?;
            let mut reader = Reader::new(&identity.group_id, &context);
            let mut chats: Vec<super::Chat> = reader
                .read(transaction, &format!("{CHATS} LIMIT 10001"))
                .await?;
            let truncated = chats.len() > 10_000;
            chats.truncate(10_000);
            session.finish().await?;
            Ok(Catalog {
                sources: revision.sources,
                chats,
                truncated,
            })
        })
        .await
        .map_err(|_| AppError::usage("history catalog exceeded its time limit"))?
    }

    pub async fn analytics_source(
        &self,
        identity: &Identity,
        allowed: &[String],
        request: &SourceQuery,
    ) -> Result<Dataset, AppError> {
        if let Some(selection) = &request.selection {
            selection.validate()?;
        }
        let context = context(
            allowed,
            request.nodes.as_deref(),
            request.selection.as_ref(),
        )?;
        tokio::time::timeout(Duration::from_secs(30), async {
            let _permit = super::execution::CAPACITY
                .acquire()
                .await
                .map_err(|_| AppError::internal("analytical service is closed"))?;
            let mut session = self
                .analytics_session(
                    &identity.group_id,
                    request.nodes.as_deref().unwrap_or(allowed),
                    30_000,
                )
                .await?;
            let transaction = session.connection();
            let mut result = read(transaction, &identity.group_id, &context).await?;
            result.scope = request.selection.as_ref().map(super::Selection::scope);
            let planner = provenance::hashed(transaction).await?;
            result.warnings =
                provenance::warnings(transaction, &identity.group_id, &context).await?;
            if request
                .selection
                .as_ref()
                .is_some_and(|selection| selection.text.is_some())
            {
                result.excluded_automated_messages =
                    provenance::automated(transaction, &identity.group_id, &context).await?;
            } else {
                result.excluded_undated_messages = provenance::undated(
                    transaction,
                    &identity.group_id,
                    &context,
                    result.scope.as_ref(),
                )
                .await?;
            }
            provenance::restore(transaction, &planner).await?;
            Reader::validate_output(&result)?;
            session.finish().await?;
            Ok(result)
        })
        .await
        .map_err(|_| AppError::usage("analytical selection exceeded its time limit"))?
    }
}

pub(super) fn context(
    allowed: &[String],
    selected: Option<&[String]>,
    selection: Option<&super::Selection>,
) -> Result<serde_json::Value, AppError> {
    let nodes = selected.unwrap_or(allowed);
    if nodes.len() > 1024 || nodes.iter().any(|node| !allowed.contains(node)) {
        return Err(AppError::usage(
            "analytical machine selection is unavailable",
        ));
    }
    Ok(serde_json::json!({"nodes": nodes, "selection": selection}))
}

async fn read(
    connection: &mut PgConnection,
    group: &str,
    context: &serde_json::Value,
) -> Result<Dataset, AppError> {
    let revision = provenance::revision(connection, group, context).await?;
    let mut dataset = Dataset::empty(revision);
    let mut reader = Reader::new(group, context);
    dataset.chats = reader.read(connection, CHATS).await?;
    dataset.turns = reader
        .read(
            connection,
            "SELECT t.source_id,t.id,t.chat_id,t.boundary,t.closed,
      (extract(epoch FROM t.created_at)*1000)::bigint AS created_at,
      (extract(epoch FROM t.updated_at)*1000)::bigint AS updated_at
      FROM mash_analytics_v1.turns t JOIN mash_query_candidate_chats c
      ON (c.group_id,c.node_id,c.id)=(t.group_id,t.node_id,t.chat_id)
      WHERE ($2->'selection'->'turns' IS NULL OR $2->'selection'->'turns'='null'::jsonb
        OR EXISTS(SELECT 1 FROM jsonb_array_elements($2->'selection'->'turns') ref
          WHERE (ref->>'source_id',ref->>'chat_id',ref->>'turn_id')=(t.source_id,t.chat_id,t.id)))
      ORDER BY t.source_id,t.id",
        )
        .await?;
    dataset.messages = reader
        .read(
            connection,
            "SELECT * FROM mash_source_messages ORDER BY source_id,chat_id,ordinal,id",
        )
        .await?;
    if context["selection"]["text"].is_null() {
        dataset.tool_calls = reader
            .read(
                connection,
                "SELECT t.source_id,t.id,t.chat_id,t.turn_id,t.call_id,t.tool_name,t.tool_kind,
             t.call_message_id,t.result_message_id,t.status,t.duration_ms,
             (extract(epoch FROM t.started_at)*1000)::bigint AS started_at,
             (extract(epoch FROM t.completed_at)*1000)::bigint AS completed_at,
             t.duration_source,t.duration_message_id,t.pairing_status,t.duration_status,
             e.call_execution,e.result_execution FROM mash_query_data_tool_calls t
             JOIN mash_query_tool_measurements e USING(source_id,id) ORDER BY t.source_id,t.id",
            )
            .await?;
    }
    dataset.memories = reader
        .read(
            connection,
            "SELECT source_id,id,kind,scope,revision,body,
      (extract(epoch FROM recorded_at)*1000)::bigint AS recorded_at FROM mash_query_data_memories r
      WHERE $2->'selection' IS NULL OR $2->'selection'='null'::jsonb
        OR EXISTS(SELECT 1 FROM mash_source_evidence e
                  WHERE (e.source_id,e.record_id,e.revision)=(r.source_id,r.id,r.revision))
      ORDER BY source_id,id",
        )
        .await?;
    dataset.evidence = reader
        .read(
            connection,
            "SELECT * FROM mash_source_evidence ORDER BY source_id,record_id,revision,message_id",
        )
        .await?;
    Ok(dataset)
}
