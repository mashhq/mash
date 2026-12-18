//! Saved-query orchestration; history execution remains the authenticated caller's.
mod calendar;
mod capacity;
mod compare;
mod input;
mod query;
#[cfg(test)]
mod tests;

use super::{Store, Work, topics};
use crate::insights::source::Claim;
use mash_protocol::{
    analytics::Scalar,
    insights::{
        Query, ResultSet, analysis,
        reports::{Action, Reports, Saved},
    },
};
use std::path::Path;

pub(in crate::insights) use super::bounds::{options as options_bytes, saved as saved_bytes};
pub(in crate::insights) use capacity::{analysis_provenance_bytes, result_bytes};
pub(in crate::insights) use input::{Operation, Request, decode};

#[derive(Debug)]
pub(in crate::insights) enum Error {
    Store(super::Error),
    Calendar(super::documents::Error),
    InvalidRequest,
    QueryRequired,
    DatasetRequired,
    ReportConflict,
    ResultMismatch,
    InvalidChart,
    ResultTooLarge,
    Retired,
    UnknownSelection,
}
pub(in crate::insights) type Result<T> = std::result::Result<T, Error>;
impl From<super::Error> for Error {
    fn from(error: super::Error) -> Self {
        Self::Store(error)
    }
}
impl From<topics::Error> for Error {
    fn from(error: topics::Error) -> Self {
        Self::Store(error.into())
    }
}
impl From<super::documents::Error> for Error {
    fn from(error: super::documents::Error) -> Self {
        Self::Calendar(error)
    }
}

/// Uploaded vectors and this digest describe a claim, never canonical authority.
pub(in crate::insights) struct AnalysisRefresh {
    pub(in crate::insights) report: Saved,
    pub(in crate::insights) options: analysis::Options,
    pub(in crate::insights) claim: Claim,
    pub(in crate::insights) embedding_batch: Option<analysis::EmbeddingBatch>,
}
pub(in crate::insights) enum Outcome {
    Complete(Box<Reports>),
    NeedsAnalysis(Box<AnalysisRefresh>),
}

fn remaining<'a>(work: &Work<'a>, held: usize) -> Result<Work<'a>> {
    work.allocation(held)?;
    Ok(Work {
        max_bytes: work
            .max_bytes
            .checked_sub(held)
            .ok_or(topics::Error::Budget)?,
        ..*work
    })
}

fn response(reports: Vec<Saved>) -> Reports {
    Reports {
        reports,
        deleted: None,
        resolved_analysis: None,
        resolved_revision: None,
        resolved_query: None,
    }
}

fn complete(value: Reports, work: &Work<'_>) -> Result<Outcome> {
    work.allocation(capacity::response(&value, work)?)?;
    Ok(Outcome::Complete(Box::new(value)))
}

pub(in crate::insights) fn handoff_bytes(
    value: &AnalysisRefresh,
    work: &Work<'_>,
) -> Result<usize> {
    capacity::handoff(value, work)
}

fn singleton(report: Saved, work: &Work<'_>) -> Result<Reports> {
    work.allocation(super::bounds::saved(&report, work)?.saturating_add(size_of::<Saved>()))?;
    let mut reports = Vec::new();
    reports
        .try_reserve_exact(1)
        .map_err(|_| topics::Error::Budget)?;
    reports.push(report);
    Ok(response(reports))
}

fn refresh_on_open(report: &Saved) -> bool {
    matches!(
        report.definition.refresh,
        mash_protocol::insights::reports::Refresh::OnOpen
    ) && !report
        .definition
        .analysis
        .as_ref()
        .is_some_and(|options| options.controls.uses_retired_topic_model(options.action))
}

fn revision(report: &Saved, expected: Option<i128>) -> Result<()> {
    if Some(i128::from(report.revision)) == expected {
        Ok(())
    } else {
        Err(super::Error::Conflict.into())
    }
}

/// This request never executes a query or accesses canonical history.
pub(in crate::insights) fn inspect(
    action: Action,
    root: &Path,
    now: jiff::Timestamp,
    work: &Work<'_>,
) -> Result<Reports> {
    let held = capacity::action(&action, work)?.saturating_add(root.as_os_str().len());
    let child = remaining(work, held)?;
    super::validate(&action, &child)?;
    let store = Store::open(root, &child)?;
    let child = remaining(&child, store.retained_bytes(&child)?)?;
    if matches!(action, Action::List) {
        return Ok(response(store.list(&child)?));
    }
    let (id, expected) = match &action {
        Action::Get { id } => (id, None),
        Action::Refresh {
            id,
            expected_revision,
        } => (id, Some(*expected_revision)),
        _ => return Err(Error::InvalidRequest),
    };
    let report = store.get(id, &child)?;
    if expected.is_some() {
        revision(&report, expected.map(i128::from))?;
    }
    let refresh = expected.is_some() || refresh_on_open(&report);
    let mut result = singleton(report, &child)?;
    if refresh {
        let report = &result.reports[0];
        let next = remaining(&child, capacity::response(&result, &child)?)?;
        result.resolved_revision = Some(report.revision);
        if report.definition.analysis.is_some() {
            result.resolved_analysis = calendar::analysis(&report.definition, now, &next)?;
        } else {
            result.resolved_query = Some(calendar::query(&report.definition, now, &next)?);
        }
    }
    child.allocation(capacity::response(&result, &child)?)?;
    drop(action);
    Ok(result)
}

/// The caller checks configuration and authorization, and holds CPU admission.
pub(in crate::insights) fn execute(
    mut request: Request,
    root: &Path,
    now: jiff::Timestamp,
    work: &Work<'_>,
) -> Result<Outcome> {
    if matches!(request.operation, Operation::ReportInspect) {
        let child = remaining(work, capacity::extras(&request, work)?)?;
        return inspect(request.action, root, now, &child)
            .and_then(|value| complete(value, &child));
    }
    let child = remaining(
        work,
        capacity::request(&request, work)?.saturating_add(root.as_os_str().len()),
    )?;
    super::validate(&request.action, &child)?;
    let store = Store::open(root, &child)?;
    let next = remaining(&child, store.retained_bytes(&child)?)?;
    let mut report = match &request.action {
        Action::List => return complete(response(store.list(&next)?), &next),
        Action::Delete {
            id,
            expected_revision,
        } => {
            store.delete(id, *expected_revision, &next)?;
            return complete(
                Reports {
                    deleted: Some(id.clone()),
                    ..response(Vec::new())
                },
                &next,
            );
        }
        Action::Save {
            definition,
            id,
            expected_revision,
        } => {
            let report = store.save(definition, id.as_deref(), *expected_revision, &next)?;
            return singleton(report, &next).and_then(|value| complete(value, &next));
        }
        Action::Duplicate {
            id,
            expected_revision,
            name,
        } => {
            let report = store.duplicate(id, *expected_revision, name, &next)?;
            return singleton(report, &next).and_then(|value| complete(value, &next));
        }
        Action::Get { id } | Action::Refresh { id, .. } => store.get(id, &next)?,
    };
    if request.resolved_revision.is_some() {
        revision(&report, request.resolved_revision)?;
    }
    if let Action::Refresh {
        expected_revision, ..
    } = request.action
    {
        revision(&report, Some(i128::from(expected_revision)))?;
    }
    let refresh = matches!(request.action, Action::Refresh { .. }) || refresh_on_open(&report);
    if refresh {
        let fitting = remaining(&next, super::bounds::saved(&report, &next)?)?;
        if report.definition.analysis.is_some() {
            return analysis_handoff(request, report, now, &fitting).map(Outcome::NeedsAnalysis);
        }
        report = query::refresh(&store, report, &mut request, &fitting)?;
    }
    let result = singleton(report, &next)?;
    child.allocation(capacity::response(&result, &child)?)?;
    drop(request);
    complete(result, &child)
}

fn analysis_handoff(
    mut request: Request,
    report: Saved,
    now: jiff::Timestamp,
    work: &Work<'_>,
) -> Result<Box<AnalysisRefresh>> {
    let claim = request.claim.take().ok_or(Error::DatasetRequired)?;
    let options = if let Some(options) = request.resolved_analysis.take() {
        revision(&report, request.resolved_revision)?;
        compare::analysis(&options, &report.definition, work)?;
        options
    } else {
        calendar::analysis(&report.definition, now, work)?.ok_or(Error::InvalidRequest)?
    };
    if options.controls.uses_retired_topic_model(options.action)
        || options.controls.uses_retired_catalog_fit(options.action)
    {
        return Err(Error::Retired);
    }
    let result = Box::new(AnalysisRefresh {
        report,
        options,
        claim,
        embedding_batch: request.embedding_batch.take(),
    });
    drop(request);
    work.allocation(capacity::handoff(&result, work)?)?;
    Ok(result)
}

/// Admit the full analytical success envelope beside all owned response data.
pub(in crate::insights) fn encode(value: &Reports, work: &Work<'_>) -> Result<Vec<u8>> {
    #[derive(serde::Serialize)]
    struct Success<'a> {
        ok: bool,
        result: &'a Reports,
    }
    let child = remaining(work, capacity::response(value, work)?)?;
    super::files::encode(
        &Success {
            ok: true,
            result: value,
        },
        0,
        mash_protocol::shared::client::analytics::RUNTIME_RESPONSE_BYTES,
        &child,
    )
    .map_err(Into::into)
}
