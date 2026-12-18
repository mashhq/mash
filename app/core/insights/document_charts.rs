//! Execute pinned saved charts within a report's scope, never widening it.
use super::{Query, Scalar, analysis, documents, reports, stored_topics};
use crate::{AppError, analytics::QueryScope, config::ResolvedConfig};
use serde::{Deserialize, Serialize};
use std::path::Path;
mod builtins;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Request {
    pub prepared: documents::PreparedDocument,
    pub section_id: String,
    pub expected_source_revision: String,
    pub hour: Option<ActivityHour>,
}

/// A heatmap cell, in the prepared report's home time zone.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActivityHour {
    pub weekday: u8,
    pub hour: u8,
}

enum Plan {
    Sql(Query),
    Analysis(analysis::Query),
    StoredTopics(stored_topics::Query),
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "DocumentChartResult")]
pub enum ResultSet {
    Chart(reports::ReportResult),
    StoredTopics(Box<stored_topics::Result>),
}

pub(super) async fn run(
    configuration: &ResolvedConfig,
    models: &Path,
    request: Request,
) -> Result<ResultSet, AppError> {
    let prepared = &request.prepared;
    let section = prepared
        .report
        .definition
        .sections
        .iter()
        .find(|section| match section {
            documents::ReportSection::Chart { id, enabled, .. }
            | documents::ReportSection::Builtin { id, enabled, .. } => {
                *enabled && *id == request.section_id
            }
            documents::ReportSection::Question { .. } => false,
        })
        .ok_or_else(|| AppError::usage("Choose an enabled chart in this report."))?;
    let plan = match (section, request.hour) {
        (
            documents::ReportSection::Builtin {
                kind: documents::ReportSectionKind::Activity,
                ..
            },
            Some(hour),
        ) => builtins::hour(prepared, hour)?,
        (_, Some(_)) => return Err(AppError::usage("Only an activity chart has hourly chats.")),
        (documents::ReportSection::Chart { definition, .. }, None) => plan(prepared, definition)?,
        (documents::ReportSection::Builtin { kind, .. }, None) => builtins::plan(prepared, *kind)?,
        (documents::ReportSection::Question { .. }, None) => {
            return Err(AppError::usage("A question section is not a chart."));
        }
    };
    // Chart-specific machine filters may be narrower, with a different revision
    // identity. Check the report's machines before and after the whole read.
    let nodes = prepared.report.definition.scope.nodes.clone();
    super::current(
        configuration,
        nodes.clone(),
        &request.expected_source_revision,
    )
    .await?;
    let result = match plan {
        Plan::Sql(query) => ResultSet::Chart(reports::ReportResult::Query(Box::new(
            super::run_query(configuration, query).await?,
        ))),
        Plan::Analysis(query) => ResultSet::Chart(reports::ReportResult::Analysis(Box::new(
            analysis::run(configuration, models, query).await?,
        ))),
        Plan::StoredTopics(query) => {
            ResultSet::StoredTopics(Box::new(stored_topics::run(configuration, query).await?))
        }
    };
    super::current(configuration, nodes, &request.expected_source_revision).await?;
    Ok(result)
}

fn plan(
    prepared: &documents::PreparedDocument,
    chart: &reports::Definition,
) -> Result<Plan, AppError> {
    let report = &prepared.report.definition;
    let scope = report.scope.query_scope(&prepared.period)?;
    let nodes = intersection(chart.nodes.clone(), report.scope.nodes.as_deref())?;
    match (&chart.sql, &chart.analysis) {
        (Some(sql), None) => {
            let mut parameters = chart.parameters.clone();
            for (name, value) in [
                ("from", &prepared.period.start),
                ("to", &prepared.period.end),
            ] {
                if chart.period.is_some() || parameters.contains_key(name) {
                    parameters.insert(name.into(), Scalar::Text(value.clone()));
                }
            }
            if parameters.contains_key("time_zone") {
                parameters.insert(
                    "time_zone".into(),
                    Scalar::Text(prepared.period.time_zone.clone()),
                );
            }
            Ok(Plan::Sql(Query {
                nodes,
                selection: Some(constrain(
                    chart.selection.clone().unwrap_or_default(),
                    &scope,
                )?),
                sql: sql.clone(),
                parameters,
                limits: super::Limits::default(),
                chart: chart.chart.clone(),
            }))
        }
        (None, Some(options)) => {
            if !matches!(
                options.action,
                analysis::Action::Topics | analysis::Action::Clusters
            ) {
                return Err(AppError::usage(
                    "A saved analysis chart must contain topics or clusters.",
                ));
            }
            let mut options = options.clone();
            options.selection.start = Some(prepared.period.start.clone());
            options.selection.end = Some(prepared.period.end.clone());
            options.selection.projects =
                intersection(options.selection.projects, scope.projects.as_deref())?;
            options.selection.agents =
                intersection(options.selection.agents, scope.agents.as_deref())?;
            options.selection.exporters =
                intersection(options.selection.exporters, scope.exporters.as_deref())?;
            options.selection.sources =
                intersection(options.selection.sources, scope.sources.as_deref())?;
            options.selection.exclude_subagents |= scope.exclude_subagents;
            options.time_zone = Some(prepared.period.time_zone.clone());
            Ok(Plan::Analysis(analysis::Query {
                nodes,
                request: options,
            }))
        }
        _ => Err(AppError::usage(
            "A saved chart needs exactly one SQL query or numerical analysis.",
        )),
    }
}

fn constrain(mut selection: QueryScope, report: &QueryScope) -> Result<QueryScope, AppError> {
    selection.start = report.start;
    selection.end = report.end;
    selection.projects = intersection(selection.projects, report.projects.as_deref())?;
    selection.agents = intersection(selection.agents, report.agents.as_deref())?;
    selection.exporters = intersection(selection.exporters, report.exporters.as_deref())?;
    selection.sources = intersection(selection.sources, report.sources.as_deref())?;
    selection.exclude_subagents |= report.exclude_subagents;
    selection.validate()?;
    Ok(selection)
}

fn intersection<T: Clone + PartialEq>(
    chart: Option<Vec<T>>,
    report: Option<&[T]>,
) -> Result<Option<Vec<T>>, AppError> {
    let selected = match (chart, report) {
        (Some(chart), Some(report)) => Some(
            chart
                .into_iter()
                .filter(|item| report.contains(item))
                .collect::<Vec<_>>(),
        ),
        (Some(chart), None) => Some(chart),
        (None, report) => report.map(<[T]>::to_vec),
    };
    if selected.as_ref().is_some_and(Vec::is_empty) {
        return Err(AppError::usage(
            "The chart's filters do not overlap this report's scope.",
        ));
    }
    Ok(selected)
}

#[cfg(test)]
mod tests;
