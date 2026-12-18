//! Canonical signals are queried with the authenticated restricted reader.
//! Runtime uploads never supply the memory, interruption counts or cache key.
use crate::{ApiError, App, Identity, analytics, usage::Asking, window::Client};
use mash_model::AppError;
use mash_protocol::{
    analytics::{Limits, Query, QueryScope, ResultSet, Scalar},
    insights::reflection::{InterruptedChat, MemoryRows, Period, rows},
};
use std::{collections::BTreeMap, time::Instant};

#[cfg(test)]
pub(super) mod tests;

const INTERRUPTIONS: &str = "SELECT source_id, chat_id, count(*) AS interruptions FROM messages \
     WHERE role = 'user' AND created_at >= CAST($from AS TIMESTAMPTZ) \
     AND created_at < CAST($to AS TIMESTAMPTZ) \
     AND content LIKE '[Request interrupted by user%' GROUP BY source_id, chat_id";

pub(super) struct Reader<'a> {
    pub app: &'a App,
    pub identity: &'a Identity,
    pub client: Option<&'a Client>,
    pub asking: Asking,
    pub nodes: Option<Vec<String>>,
    pub period: &'a Period,
    pub deadline: Instant,
}

impl Reader<'_> {
    /// Omit incomplete memory facts, rather than count a partial bounded read.
    /// Reads are optional independently of records and supersession links.
    pub async fn memory(&self, scope: Option<QueryScope>) -> Option<MemoryRows> {
        use mash_protocol::analytics::{
            REFLECTION_MEMORY, REFLECTION_MEMORY_LINKS, REFLECTION_MEMORY_READS,
        };
        let query = |sql| self.query(sql, scope.clone(), 2_000, 8_000_000, true);
        let records = complete(query(REFLECTION_MEMORY).await.ok()?)?;
        let links = complete(query(REFLECTION_MEMORY_LINKS).await.ok()?)?;
        let reads = query(REFLECTION_MEMORY_READS)
            .await
            .ok()
            .and_then(complete)
            .and_then(|result| result.rows.iter().map(|row| rows::asked(row)).collect());
        Some(MemoryRows {
            records: records
                .rows
                .iter()
                .map(|row| rows::record(row))
                .collect::<Option<_>>()?,
            links: links
                .rows
                .iter()
                .map(|row| rows::link(row))
                .collect::<Option<_>>()?,
            reads,
        })
    }

    pub async fn interruptions(
        &self,
        scope: Option<QueryScope>,
    ) -> Result<Option<Vec<InterruptedChat>>, ApiError> {
        let result = self
            .query(INTERRUPTIONS, scope, 10_000, 4_000_000, true)
            .await?;
        let Some(result) = complete(result) else {
            return Ok(None);
        };
        result
            .rows
            .iter()
            .map(|row| interrupted(row))
            .collect::<Result<_, _>>()
            .map(Some)
    }

    /// Caller supplies the resolved period scope, so a body fingerprint never
    /// determines which cached result the authenticated group may read.
    pub async fn fingerprint(&self, scope: QueryScope) -> Option<String> {
        let result = self
            .query(
                mash_protocol::analytics::REFLECTION_FINGERPRINT,
                Some(scope),
                1,
                64 * 1024,
                false,
            )
            .await
            .ok()?;
        rows::fingerprint(&complete(result)?)
    }

    async fn query(
        &self,
        sql: &str,
        scope: Option<QueryScope>,
        max_rows: u32,
        max_bytes: u32,
        parameters: bool,
    ) -> Result<ResultSet, ApiError> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(AppError::usage("Reflection exceeded its execution deadline").into());
        }
        let timeout_ms = u32::try_from(remaining.as_millis())
            .unwrap_or(u32::MAX)
            .clamp(1, 30_000);
        let input = Query {
            nodes: self.nodes.clone(),
            selection: scope,
            sql: sql.to_owned(),
            parameters: if parameters {
                BTreeMap::from([
                    ("from".into(), Scalar::Text(self.period.start.clone())),
                    ("to".into(), Scalar::Text(self.period.end.clone())),
                ])
            } else {
                BTreeMap::new()
            },
            limits: Limits {
                max_rows,
                max_bytes,
                timeout_ms,
            },
        };
        analytics::query_data(
            self.app,
            self.identity,
            self.client,
            self.asking.clone(),
            &input,
        )
        .await
    }
}

fn complete(result: ResultSet) -> Option<ResultSet> {
    (!result.truncated).then_some(result)
}

fn interrupted(row: &[Scalar]) -> Result<InterruptedChat, ApiError> {
    let count = match row.get(2) {
        Some(Scalar::Integer(value)) => u64::try_from(*value).ok(),
        Some(Scalar::Text(value)) => value.parse().ok(),
        _ => None,
    };
    match (row.first(), row.get(1), count) {
        (Some(Scalar::Text(source)), Some(Scalar::Text(chat)), Some(count)) if count > 0 => {
            Ok(InterruptedChat {
                source_id: source.clone(),
                chat_id: chat.clone(),
                count,
            })
        }
        _ => Err(AppError::shared("Mash answered interruption counts with an invalid row").into()),
    }
}
