//! One typed analytical request compiled through the ordinary guarded SQL path.
mod adapter;
mod annotation_fields;
mod arithmetic;
mod catalog;
mod compiler;
#[cfg(test)]
mod concurrency_tests;
mod dimensions;
#[cfg(test)]
mod edge_tests;
mod evidence;
mod examples;
mod fields;
mod filters;
mod measures;
#[cfg(test)]
mod origin_tests;
#[cfg(test)]
mod postgres_tests;
#[cfg(test)]
mod reshape_tests;
#[cfg(test)]
mod session_tests;
mod sessions;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tool_tests;
mod topic_fields;
mod types;
mod validate;

pub use catalog::catalog;
pub use types::*;

use super::Query;
use crate::AppError;
use sea_query::PostgresQueryBuilder;

pub fn compile(request: &Request) -> Result<Inspection, AppError> {
    compile_limited(request, request.limit)
}

/// The query that reads one row past the request's own `limit`, so execution
/// can tell a result that ends there from one that was cut.
pub(super) struct Probe {
    pub query: Query,
    pub limit: usize,
}

/// The request as written and, when its `limit` can be probed, the query to
/// run in its place. There is none when the row cap is below the limit or
/// evidence replaces it.
pub(super) fn compile_probing(request: &Request) -> Result<(Inspection, Option<Probe>), AppError> {
    let inspection = compile(request)?;
    let limit = request
        .limit
        .filter(|limit| request.evidence.is_none() && *limit <= request.limits.max_rows);
    let probe = match limit {
        Some(limit) => Some(Probe {
            query: compile_limited(request, Some(limit + 1))?.query,
            limit: limit as usize,
        }),
        None => None,
    };
    Ok((inspection, probe))
}

/// Advice for a result whose `limit` left rows out.
pub(super) fn limit_reached(limit: usize) -> Advice {
    Advice {
        code: "limit_reached".into(),
        message: format!(
            "More rows matched than the request's limit of {limit}; this result holds the first {limit} in the requested order. Raise limit to read more."
        ),
    }
}

fn compile_limited(request: &Request, limit: Option<u32>) -> Result<Inspection, AppError> {
    let grain = validate::request(request)?;
    let compiled = compiler::compile(request, grain, limit)?;
    let query = if request.evidence.is_some() {
        evidence::compile(request, grain, &compiled)?
    } else {
        compiler::project(&compiled, request)?
    };
    let (sql, values) = if grain == Grain::Sessions {
        query
            .with(sessions::with(
                request
                    .session
                    .as_ref()
                    .map_or(sessions::STORED_IDLE_MINUTES, |session| {
                        session.idle_minutes
                    }),
            ))
            .build(PostgresQueryBuilder)
    } else {
        query.build(PostgresQueryBuilder)
    };
    let logical = adapter::adapt(&sql, values)?;
    let query = Query {
        nodes: request.nodes.clone(),
        selection: request.selection.clone(),
        limits: request.limits.clone(),
        sql: logical.sql,
        parameters: logical.parameters,
    };
    query.validate()?;
    Ok(Inspection {
        version: 1,
        query,
        grain,
        measures: compiled
            .measures
            .into_iter()
            .map(|measure| measure.metadata)
            .collect(),
        advice: advice(request, grain),
    })
}

fn advice(request: &Request, grain: Grain) -> Vec<Advice> {
    let mut advice = Vec::new();
    if request.select.iter().any(|field| field == "dialogue_text")
        || request.group_by.iter().any(
            |dimension| matches!(dimension, Dimension::Field(field) if field == "dialogue_text"),
        )
        || request
            .aggregates
            .iter()
            .any(|aggregate| aggregate.field.as_deref() == Some("dialogue_text"))
        || request
            .filter
            .iter()
            .chain(
                request
                    .measures
                    .iter()
                    .filter_map(|measure| measure.filter.as_ref()),
            )
            .chain(
                request
                    .aggregates
                    .iter()
                    .filter_map(|aggregate| aggregate.filter.as_ref()),
            )
            .any(|filter| filters::uses_field(filter, "dialogue_text"))
    {
        advice.push(Advice { code: "dialogue_text_cost".into(), message: "This request materializes dialogue text. For length or presence questions, dialogue_characters and has_dialogue use stored metadata.".into() });
    }
    if grain == Grain::Sessions {
        let stored = sessions::stored(
            request
                .session
                .as_ref()
                .map_or(sessions::STORED_IDLE_MINUTES, |session| {
                    session.idle_minutes
                }),
        );
        advice.push(if stored {
            Advice { code: "session_window".into(), message: "Sessions at the default 30-minute idle time are stored with each chat. Each belongs to the period its start falls in and is counted whole, never clipped to the window. Single-event sessions have zero duration. Undated messages are excluded.".into() }
        } else {
            Advice { code: "session_window".into(), message: "Sessions at another idle time sort the selected dated messages by source, chat and event order. Their spans are clipped to the selected window, and busy_minutes, session_turns and session_tool_calls are unknown. Single-event sessions have zero duration. Undated messages are excluded.".into() }
        });
    }
    if request
        .measures
        .iter()
        .any(|measure| measure.name.contains("p95"))
        || request
            .aggregates
            .iter()
            .any(|aggregate| aggregate.op == AggregateOp::Percentile)
    {
        advice.push(Advice {
            code: "exact_percentile".into(),
            message: "Exact continuous percentiles order the eligible values within each group."
                .into(),
        });
    }
    if grain == Grain::ToolCalls {
        advice.push(Advice { code: "tool_coverage".into(), message: "Duration aggregates use measured, unambiguous values. Include tool_calls and measured_tool_calls to report measurement coverage.".into() });
    }
    if !request.calculations.is_empty() {
        advice.push(Advice { code: "safe_arithmetic".into(), message: "Division by zero returns NULL. Totals span groups after aggregate filters and before top-N limits.".into() });
    }
    if let Some(evidence) = &request.evidence {
        advice.push(Advice { code: "evidence_limit".into(), message: format!("Evidence returns the latest {} matching conversations with full source and chat identities. Compare its source revision with the supporting aggregate result.", evidence.limit) });
    }
    advice
}
