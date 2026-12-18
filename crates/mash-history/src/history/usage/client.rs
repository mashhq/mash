//! Authenticated client diagnostics share retention and erasure with reads.
use super::{HistoryStore, database};
use crate::{AppError, shared::server::Identity};
use mash_protocol::usage::{Fence, Receipt, Upload};
use sqlx::PgConnection;

const FENCE: &str = "SELECT m.instance, coalesce(f.generation,0), f.erased_at_ms
    FROM mash.machines m LEFT JOIN mash.usage_fences f USING (group_id)
    WHERE m.group_id=$1 AND m.node_id=$2";

pub(super) async fn advance(connection: &mut PgConnection, group: &str) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO mash.usage_fences(group_id,generation,erased_at_ms)
         VALUES ($1,1,floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint)
         ON CONFLICT (group_id) DO UPDATE SET generation=mash.usage_fences.generation+1,
             erased_at_ms=greatest(mash.usage_fences.erased_at_ms,excluded.erased_at_ms)",
    )
    .bind(group)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

impl HistoryStore {
    pub async fn usage_fence(&self, caller: &Identity) -> Result<Option<Fence>, AppError> {
        let current: Option<(String, i64, Option<i64>)> = sqlx::query_as(FENCE)
            .bind(&caller.group_id)
            .bind(&caller.node_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(database)?;
        Ok(current.map(|(source_id, generation, _)| Fence {
            source_id,
            generation,
        }))
    }

    /// Accept a batch under the forget/clear lock. Replaying a committed
    /// client event returns the same ID and never updates an existing event.
    pub async fn record_client_usage(
        &self,
        caller: &Identity,
        batch: Upload,
        oldest_ms: i64,
        latest_ms: i64,
    ) -> Result<Receipt, AppError> {
        batch.validate()?;
        let mut transaction = self.pool.begin().await.map_err(database)?;
        super::super::projects::lookup::lock(&mut transaction, &caller.group_id).await?;
        let current: Option<(String, i64, Option<i64>)> = sqlx::query_as(FENCE)
            .bind(&caller.group_id)
            .bind(&caller.node_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(database)?;
        let mut acknowledged = Vec::with_capacity(batch.observations.len());
        let matches = current.as_ref().is_some_and(|(source_id, generation, _)| {
            source_id == &batch.fence.source_id && *generation == batch.fence.generation
        });
        let erased_at = current.and_then(|(_, _, floor)| floor);
        for event in batch.observations {
            if matches
                && (oldest_ms..=latest_ms).contains(&event.at_ms)
                && erased_at.is_none_or(|floor| event.at_ms > floor)
            {
                let diagnostics = serde_json::json!({
                    "surface": event.surface,
                    "client": event.client,
                    "ranks": event.ranks,
                });
                sqlx::query(
                    "INSERT INTO mash.usage_events(group_id,node_id,occurred_at,operation,
                         parameters,outcome,error_kind,result_count,results,latency_ms,
                         call_id,client_event_id)
                     SELECT $1,$2,$3,'client.'||$4,$5,$6,$7,$8,$9,$10,$11,$11
                     WHERE NOT EXISTS (
                         SELECT 1 FROM jsonb_array_elements($9) AS s
                         WHERE (s->>'kind'='chat' AND NOT EXISTS (
                             SELECT 1 FROM mash.chats c
                             WHERE c.group_id=$1 AND c.node_id=s->>'node' AND c.id=s->>'chat'
                             AND NOT EXISTS (
                                 SELECT 1 FROM mash.tombstones t
                                 WHERE t.group_id=c.group_id AND t.node_id=c.node_id AND t.chat_id=c.id
                             )
                         )) OR (s->>'kind'='record' AND NOT EXISTS (
                             SELECT 1 FROM mash.records r
                             WHERE r.group_id=$1 AND r.node_id=s->>'node' AND r.id=s->>'record'
                             AND NOT r.forgotten
                         ))
                     )
                     ON CONFLICT (group_id,node_id,client_event_id)
                         WHERE client_event_id IS NOT NULL DO NOTHING",
                )
                .bind(&caller.group_id)
                .bind(&caller.node_id)
                .bind(event.at_ms)
                .bind(event.command.as_str())
                .bind(sqlx::types::Json(diagnostics))
                .bind(event.outcome.as_str())
                .bind(event.error_kind.map(mash_model::ErrorKind::name))
                .bind(event.result_count.map(|count| i64::try_from(count).unwrap_or(i64::MAX)))
                .bind(sqlx::types::Json(event.subjects))
                .bind(i64::try_from(event.duration_ms).unwrap_or(i64::MAX))
                .bind(&event.call_id)
                .execute(&mut *transaction)
                .await
                .map_err(database)?;
            }
            acknowledged.push(event.call_id);
        }
        transaction.commit().await.map_err(database)?;
        Ok(Receipt { acknowledged })
    }
}
