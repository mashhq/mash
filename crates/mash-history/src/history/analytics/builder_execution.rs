//! Execute compiled analytical requests through the scoped query boundary.
use super::{
    BuilderResponse, ResultSet, bound_result_rows, builder, encoded_size,
    trace::{TracePhase, phase},
};
use crate::{AppError, history::HistoryStore, shared::server::Identity};
use std::time::{Duration, Instant};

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
        phase(TracePhase::Builder, async {
            tokio::time::timeout(
                limit,
                self.execute_builder(identity, allowed_nodes, request),
            )
            .await
            .map_err(|_| AppError::query_timeout(limit))?
        })
        .await
    }

    async fn execute_builder(
        &self,
        identity: &Identity,
        allowed_nodes: &[String],
        request: builder::Request,
    ) -> Result<BuilderResponse, AppError> {
        let started = Instant::now();
        let (mut inspection, probe) = phase(
            TracePhase::BuilderCompile,
            crate::blocking(move || builder::compile_probing(&request)),
        )
        .await?;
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
        phase(TracePhase::BuilderResultSize, async {
            let size = encoded_size(&response)?;
            bound_result_rows(
                &mut response.result.rows,
                &mut response.result.truncated,
                size,
                inspection.query.limits.max_bytes as usize,
            )
        })
        .await?;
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
