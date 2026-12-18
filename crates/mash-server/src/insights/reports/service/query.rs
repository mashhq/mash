//! Match the resolved service query before attaching a transient chart result.
use super::{Error, Request, Result, ResultSet, Store, Work, capacity, compare, remaining};
use mash_protocol::insights::{
    Provenance,
    reports::{ReportResult, Saved},
};
use serde::Serialize;
use std::io::{self, Write};

pub(super) fn refresh(
    store: &Store,
    report: Saved,
    request: &mut Request,
    work: &Work<'_>,
) -> Result<Saved> {
    let query_input = request
        .resolved_query
        .as_ref()
        .ok_or(Error::QueryRequired)?;
    if request.query_result.is_none() || request.resolved_revision.is_none() {
        return Err(Error::QueryRequired);
    }
    let child = remaining(work, query_input.retained_bytes())?;
    let query = query_input.canonical(&child)?;
    let child = remaining(work, super::super::bounds::query(&query, work)?)?;
    let work = &child;
    super::revision(&report, request.resolved_revision)?;
    let definition = &report.definition;
    if definition.sql.as_ref() != Some(&query.sql)
        || query.selection != definition.selection
        || query.nodes != definition.nodes
        || !compare::chart(query.chart.as_ref(), definition.chart.as_ref(), work)?
        || !compare::parameters(
            &query.parameters,
            &definition.parameters,
            definition.period.is_some(),
        )
    {
        return Err(Error::ReportConflict);
    }
    let input = request.query_result.take().ok_or(Error::QueryRequired)?;
    let child = remaining(work, input.retained_bytes())?;
    let mut result = input.canonical(&child)?;
    drop(input);
    let Provenance::Query(provenance) = &result.provenance else {
        return Err(Error::ResultMismatch);
    };
    if provenance.sql != query.sql
        || provenance.scope != query.selection
        || !compare::parameters(&provenance.parameters, &query.parameters, false)
    {
        return Err(Error::ResultMismatch);
    }
    if let Some(chart) = &definition.chart {
        let held = capacity::result_bytes(&result, work)?
            .saturating_add(super::super::bounds::saved(&report, work)?);
        let child = remaining(work, held)?;
        // Validate ALL rows before any output-tail trimming.
        chart
            .validate_rows(&result.columns, &result.rows)
            .map_err(|_| Error::InvalidChart)?;
        child.allocation(super::super::bounds::definition(definition, &child)?)?;
        result.visualization = Some(chart.clone());
    }
    limit(&mut result, query.limits.max_bytes as usize, work)?;
    let held = capacity::result_bytes(&result, work)?;
    let revision = report.revision;
    drop(report);
    let child = remaining(work, held)?;
    let mut report = store.refreshed_definition(query_id(&request.action)?, revision, &child)?;
    report.result = Some(ReportResult::Query(Box::new(result)));
    Ok(report)
}

fn query_id(action: &mash_protocol::insights::reports::Action) -> Result<&str> {
    match action {
        mash_protocol::insights::reports::Action::Get { id }
        | mash_protocol::insights::reports::Action::Refresh { id, .. } => Ok(id),
        _ => Err(Error::InvalidRequest),
    }
}

struct Count<'a, 'b> {
    bytes: usize,
    work: &'a Work<'b>,
}
impl Write for Count<'_, '_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.work
            .check()
            .map_err(|_| io::Error::other("report output stopped"))?;
        self.bytes = self
            .bytes
            .checked_add(data.len())
            .ok_or_else(|| io::Error::other("report output overflow"))?;
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn size(value: &impl Serialize, work: &Work<'_>) -> Result<usize> {
    let mut writer = Count { bytes: 0, work };
    if serde_json::to_writer(&mut writer, value).is_err() {
        work.check()?;
        return Err(Error::InvalidRequest);
    }
    Ok(writer.bytes)
}

/// Same tail-removal rule as `QueryResult.enforce_byte_limit`, including its
/// initial-size accounting and final exact envelope recheck.
pub(super) fn limit(result: &mut ResultSet, maximum: usize, work: &Work<'_>) -> Result<()> {
    #[derive(Serialize)]
    struct Success<'a> {
        ok: bool,
        result: &'a ResultSet,
    }
    let mut bytes = size(&Success { ok: true, result }, work)?;
    while bytes > maximum && !result.rows.is_empty() {
        work.check()?;
        let removed = result.rows.pop().ok_or(Error::InvalidRequest)?;
        bytes = bytes.saturating_sub(size(&removed, work)?.saturating_add(1));
        result.truncated = true;
    }
    if size(&Success { ok: true, result }, work)? > maximum {
        return Err(Error::ResultTooLarge);
    }
    Ok(())
}
