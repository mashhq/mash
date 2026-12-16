//! Execute compiled analytical requests through the scoped query boundary.
use super::{ResultSet, Scalar, builder};
use crate::{AppError, history::HistoryStore, shared::server::Identity};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuilderTiming {
    /// Milliseconds waiting for the service's analytical admission semaphore.
    pub queue: f64,
    /// Milliseconds acquiring a database session, preparing, executing and
    /// decoding the bounded result, and completing the read-only transaction.
    pub database: f64,
    /// Server compilation and execution milliseconds, excluding HTTP transit
    /// and final response serialization.
    pub total: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BuilderResponse {
    pub version: u32,
    pub result: ResultSet,
    pub timing_ms: BuilderTiming,
    pub advice: Vec<builder::Advice>,
}

impl HistoryStore {
    pub async fn analyze_builder(
        &self,
        identity: &Identity,
        allowed_nodes: &[String],
        request: builder::Request,
    ) -> Result<BuilderResponse, AppError> {
        if !(1..=120_000).contains(&request.limits.timeout_ms) {
            return Err(AppError::usage("invalid analytical execution deadline"));
        }
        let limit = Duration::from_millis(u64::from(request.limits.timeout_ms));
        tokio::time::timeout(
            limit,
            self.execute_builder(identity, allowed_nodes, request),
        )
        .await
        .map_err(|_| AppError::query_timeout(limit))?
    }

    async fn execute_builder(
        &self,
        identity: &Identity,
        allowed_nodes: &[String],
        request: builder::Request,
    ) -> Result<BuilderResponse, AppError> {
        let started = Instant::now();
        let (mut inspection, probe) =
            crate::blocking(move || builder::compile_probing(&request)).await?;
        let query = probe
            .as_ref()
            .map_or(&inspection.query, |probe| &probe.query);
        let (mut result, mut timing_ms) = self
            .analyze_measured(identity, allowed_nodes, query)
            .await?;
        if let Some(probe) = probe {
            // The rows returned are those of the request as written.
            result
                .provenance
                .parameters
                .clone_from(&inspection.query.parameters);
            note_limit(&mut result, &mut inspection.advice, probe.limit);
        }
        timing_ms.total = started.elapsed().as_secs_f64() * 1000.0;
        let mut response = BuilderResponse {
            version: 1,
            result,
            timing_ms,
            advice: inspection.advice,
        };
        let size = encoded_size(&response)?;
        bound_result_rows(
            &mut response.result.rows,
            &mut response.result.truncated,
            size,
            inspection.query.limits.max_bytes as usize,
        )?;
        Ok(response)
    }
}

/// Drop the row read past the request's own limit and say that more matched.
/// A cap that cut only that extra row removed nothing the caller asked for,
/// so `truncated` keeps meaning that a row or byte cap shortened the answer.
pub(super) fn note_limit(result: &mut ResultSet, advice: &mut Vec<builder::Advice>, limit: usize) {
    if result.rows.len() > limit {
        result.rows.truncate(limit);
    } else if result.rows.len() == limit && result.truncated {
        result.truncated = false;
    } else {
        return;
    }
    advice.push(builder::limit_reached(limit));
}

/// Encoded JSON plus the CLI's trailing newline counts toward the response cap.
pub fn encoded_size(value: &impl Serialize) -> Result<usize, AppError> {
    serde_json::to_vec(value)
        .map(|bytes| bytes.len() + 1)
        .map_err(|_| AppError::internal("analytical response could not be encoded"))
}

/// Remove trailing overflow rows without repeatedly encoding the
/// whole result. `size` must include the final envelope and all its metadata.
pub fn bound_result_rows(
    rows: &mut Vec<Vec<Scalar>>,
    truncated: &mut bool,
    mut size: usize,
    maximum: usize,
) -> Result<(), AppError> {
    while size > maximum {
        let Some(row) = rows.pop() else {
            return Err(AppError::usage(format!(
                "the result's columns and sources alone exceed its {maximum}-byte limit; select fewer columns or allow more bytes (up to 16000000)"
            )));
        };
        size -= encoded_size(&row)? - 1 + usize::from(!rows.is_empty());
        if !*truncated {
            size -= 1; // JSON true is one byte shorter than false.
            *truncated = true;
        }
    }
    Ok(())
}
