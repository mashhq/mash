//! Live owned capacities, including unused vector slots retained across refresh.
mod result;
use super::{AnalysisRefresh, Request, Result, Work};
use mash_protocol::insights::{
    analysis,
    reports::{Action, ReportResult, Reports},
};

pub(super) fn action(value: &Action, work: &Work<'_>) -> Result<usize> {
    let mut bytes = size_of::<Action>();
    match value {
        Action::List => {}
        Action::Get { id } | Action::Delete { id, .. } | Action::Refresh { id, .. } => {
            bytes = bytes.saturating_add(id.capacity());
        }
        Action::Duplicate { id, name, .. } => {
            bytes = bytes
                .saturating_add(id.capacity())
                .saturating_add(name.capacity());
        }
        Action::Save { definition, id, .. } => {
            bytes = bytes.saturating_add(super::super::bounds::definition(definition, work)?);
            bytes = bytes.saturating_add(id.as_ref().map_or(0, String::capacity));
        }
    }
    work.allocation(bytes)?;
    Ok(bytes)
}

fn batch(value: &analysis::EmbeddingBatch, work: &Work<'_>) -> Result<usize> {
    let mut bytes = size_of_val(value)
        .saturating_add(value.recipe.capacity())
        .saturating_add(value.model.capacity())
        .saturating_add(value.device.capacity())
        .saturating_add(
            value
                .vectors
                .capacity()
                .saturating_mul(size_of::<analysis::EmbeddingVector>()),
        );
    for row in &value.vectors {
        work.check()?;
        bytes = bytes
            .saturating_add(row.fingerprint.capacity())
            .saturating_add(row.values.capacity().saturating_mul(size_of::<f64>()));
        work.allocation(bytes)?;
    }
    Ok(bytes)
}

pub(super) fn extras(value: &Request, work: &Work<'_>) -> Result<usize> {
    let mut bytes = size_of::<Request>();
    if let Some(value) = &value.resolved_query {
        bytes = bytes.saturating_add(value.retained_bytes());
    }
    if let Some(value) = &value.resolved_analysis {
        bytes = bytes.saturating_add(super::super::bounds::options(value, work)?);
    }
    if let Some(value) = &value.query_result {
        bytes = bytes.saturating_add(value.retained_bytes());
    }
    if let Some(value) = &value.claim {
        bytes = bytes.saturating_add(value.retained_bytes(work)?);
    }
    if let Some(value) = &value.embedding_batch {
        bytes = bytes.saturating_add(batch(value, work)?);
    }
    work.allocation(bytes)?;
    Ok(bytes)
}
pub(super) fn request(value: &Request, work: &Work<'_>) -> Result<usize> {
    let bytes = extras(value, work)?.saturating_add(action(&value.action, work)?);
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(super) fn handoff(value: &AnalysisRefresh, work: &Work<'_>) -> Result<usize> {
    let mut bytes = size_of_val(value)
        .saturating_add(super::super::bounds::saved(&value.report, work)?)
        .saturating_add(super::super::bounds::options(&value.options, work)?)
        .saturating_add(value.claim.retained_bytes(work)?);
    if let Some(batch) = &value.embedding_batch {
        bytes = bytes.saturating_add(self::batch(batch, work)?);
    }
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(super) fn response(value: &Reports, work: &Work<'_>) -> Result<usize> {
    let mut bytes = size_of_val(value).saturating_add(
        value
            .reports
            .capacity()
            .saturating_mul(size_of::<mash_protocol::insights::reports::Saved>()),
    );
    for saved in &value.reports {
        bytes = bytes.saturating_add(super::super::bounds::saved(saved, work)?);
        match &saved.result {
            None => {}
            Some(ReportResult::Query(value)) => {
                bytes = bytes.saturating_add(result::result(value, work)?);
            }
            // This helper returns no fitted analysis results. The native caller
            // owns presentation and its existing fitted-result admission.
            Some(ReportResult::Analysis(_)) => return Err(super::Error::InvalidRequest),
        }
        work.allocation(bytes)?;
    }
    if let Some(value) = &value.resolved_query {
        bytes = bytes.saturating_add(super::super::bounds::query(value, work)?);
    }
    if let Some(value) = &value.resolved_analysis {
        bytes = bytes.saturating_add(super::super::bounds::options(value, work)?);
    }
    bytes = bytes.saturating_add(value.deleted.as_ref().map_or(0, String::capacity));
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(in crate::insights) use result::{
    analysis_provenance as analysis_provenance_bytes, result as result_bytes,
};
