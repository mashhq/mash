use super::{Head, HistoryStore, database};
use crate::{AppError, shared::protocol::coverage, shared::server::Identity};
use sqlx::{FromRow, types::Json};

#[cfg(test)]
mod tests;

#[derive(FromRow)]
struct Row {
    node_id: String,
    head: Json<Head>,
    chats: i64,
    messages: i64,
    earliest_message_at: Option<i64>,
    latest_message_at: Option<i64>,
}

impl HistoryStore {
    /// Counts and coverage certificates come from one PostgreSQL snapshot.
    pub async fn coverage(
        &self,
        identity: &Identity,
        request: &coverage::Request,
    ) -> Result<Vec<coverage::Member>, AppError> {
        request.validate()?;
        let milliseconds = |value: Option<i64>| {
            value
                .map(|value| {
                    value.checked_mul(1000).ok_or_else(|| {
                        AppError::usage("coverage timestamp is outside the supported range")
                    })
                })
                .transpose()
        };
        let providers: Vec<_> = request.provider.iter().map(ToString::to_string).collect();
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        sqlx::query("SET LOCAL statement_timeout='30s'")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let rows = sqlx::query_as::<_, Row>(
            "SELECT n.node_id,n.head,scoped.* FROM mash.machines n
             CROSS JOIN LATERAL (
                 SELECT count(DISTINCT c.id) FILTER (
                            WHERE ($4::bigint IS NULL AND $5::bigint IS NULL) OR m.id IS NOT NULL
                        ) AS chats,
                        count(m.id) AS messages,min(m.created_at) AS earliest_message_at,
                        max(m.created_at) AS latest_message_at
                 FROM mash.chats c LEFT JOIN mash.messages m
                   ON m.group_id=c.group_id AND m.node_id=c.node_id AND m.chat_id=c.id
                   AND ($4::bigint IS NULL OR m.created_at >= $4)
                   AND ($5::bigint IS NULL OR m.created_at < $5)
                 WHERE c.group_id=n.group_id AND c.node_id=n.node_id
                   AND (cardinality($3::text[])=0 OR c.provider=ANY($3))
             ) scoped
             WHERE n.group_id=$1 AND n.head IS NOT NULL
               AND (cardinality($2::text[])=0 OR n.node_id=ANY($2)) ORDER BY n.node_id",
        )
        .bind(&identity.group_id)
        .bind(&request.node)
        .bind(&providers)
        .bind(milliseconds(request.after)?)
        .bind(milliseconds(request.before)?)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database)?;
        transaction.commit().await.map_err(database)?;
        rows.into_iter()
            .map(|row| {
                let count = |value| {
                    u64::try_from(value)
                        .map_err(|_| AppError::database_data("negative history coverage count"))
                };
                Ok(coverage::Member {
                    node_id: row.node_id,
                    source_coverage: row.head.0.source_coverage,
                    retained: crate::storage::coverage::Retained {
                        chats: count(row.chats)?,
                        messages: count(row.messages)?,
                        earliest_message_at: row.earliest_message_at,
                        latest_message_at: row.latest_message_at,
                    },
                })
            })
            .collect()
    }
}
