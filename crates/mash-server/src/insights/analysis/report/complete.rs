//! Final saved-definition revision and full response admission; no persistence of fits.
use super::{Code, reports, service, topics};
use crate::insights::analysis::{category, output};
use mash_protocol::insights::{
    analysis_result::Result as AnalysisResult,
    reports::{ReportResult, Reports, Saved},
};
use std::path::Path;
#[derive(serde::Serialize)]
struct Success<'a> {
    ok: bool,
    result: &'a Reports,
}
#[cfg(test)]
mod tests;

pub(super) fn remaining<'a>(
    work: &topics::Work<'a>,
    held: usize,
) -> reports::Result<topics::Work<'a>> {
    work.allocation(held)?;
    Ok(topics::Work {
        max_bytes: work
            .max_bytes
            .checked_sub(held)
            .ok_or(topics::Error::Budget)?,
        ..*work
    })
}

pub(super) fn finish(
    directory: &Path,
    original: &Saved,
    result: Box<AnalysisResult>,
    work: &topics::Work<'_>,
    timeout: Code,
) -> reports::Result<Vec<u8>> {
    let result_bytes = category::retained::bytes(&result, work)?;
    let saved_bytes = service::saved_bytes(original, work)?;
    let child = remaining(work, result_bytes.saturating_add(saved_bytes))?;
    let store = reports::Store::open(directory, &child)?;
    let child = remaining(&child, store.retained_bytes(&child)?)?;
    let mut saved = store.refreshed_definition(&original.id, original.revision, &child)?;
    let held = service::saved_bytes(&saved, &child)?.saturating_add(size_of::<Saved>());
    let encoding = remaining(&child, held)?;
    saved.result = Some(ReportResult::Analysis(result));
    let mut values = Vec::new();
    values
        .try_reserve_exact(1)
        .map_err(|_| topics::Error::Budget)?;
    values.push(saved);
    let response = Reports {
        reports: values,
        deleted: None,
        resolved_analysis: None,
        resolved_revision: None,
        resolved_query: None,
    };
    // Historical report refresh has only the transport envelope bound here;
    // fitted presentation separately enforces the requested analysis limit.
    Ok(output::bounded(
        &Success {
            ok: true,
            result: &response,
        },
        mash_protocol::shared::client::analytics::RUNTIME_RESPONSE_BYTES,
        &encoding,
        timeout,
    )
    .unwrap_or_else(|error| error))
}
