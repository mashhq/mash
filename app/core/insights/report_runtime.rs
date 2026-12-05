//! Saved definitions reuse selected-source analysis and revision-checked refresh.
use super::{Action, Reports};
use crate::{
    AppError,
    config::ResolvedConfig,
    core::insights::{self, analysis, types::ProcessRequest},
};
use std::path::Path;

pub(in crate::core::insights) async fn run(
    configuration: &ResolvedConfig,
    database: &Path,
    models: &Path,
    scope: insights::Scope,
    request: Action,
) -> Result<Reports, AppError> {
    validate(&request, scope)?;
    let executable = &configuration.analytics.executable;
    let directory = super::directory(database).join(scope.name());
    let inspected: Reports = if matches!(&request, Action::Get { .. } | Action::Refresh { .. }) {
        insights::runtime::invoke(
            executable,
            &directory,
            ProcessRequest::ReportInspect {
                request: request.clone(),
            },
            10_000,
        )
        .await?
    } else {
        Reports {
            reports: Vec::new(),
            deleted: None,
            resolved_analysis: None,
            resolved_revision: None,
            resolved_plan: None,
        }
    };
    let executes = matches!(&request, Action::Refresh { .. })
        || (matches!(&request, Action::Get { .. })
            && inspected
                .reports
                .iter()
                .any(|report| matches!(report.definition.refresh, super::Refresh::OnOpen)));
    let selected = inspected
        .resolved_analysis
        .as_ref()
        .map(analysis::selection)
        .transpose()?;
    let query_plan = inspected.resolved_plan.clone();
    let snapshot = if executes {
        if let Some(selection) = selected.clone() {
            Some(analysis::source(configuration, database, scope, selection).await?)
        } else {
            let plan = query_plan.clone().ok_or_else(|| {
                AppError::usage("Mash Insights did not provide the saved query's read plan")
            })?;
            Some(insights::source_planned(configuration, database, scope, plan).await?)
        }
    } else {
        None
    };
    let snapshot_id = snapshot
        .as_ref()
        .map(|snapshot| snapshot.snapshot_id.clone());
    let batch = match (&snapshot, &inspected.resolved_analysis) {
        (Some(snapshot), Some(options)) => {
            analysis::validate(options)?;
            analysis::prepare_embeddings(configuration, database, models, snapshot, options).await?
        }
        _ => None,
    };
    let result: Reports = insights::runtime::invoke(
        executable,
        &directory,
        ProcessRequest::Report {
            snapshot,
            request,
            embedding_batch: batch,
            resolved_analysis: inspected.resolved_analysis,
            resolved_revision: inspected.resolved_revision,
        },
        120_000,
    )
    .await?;
    for report in &result.reports {
        if let Some(super::ReportResult::Analysis(analysis)) = &report.result {
            analysis.validate_timeline()?;
        }
    }
    if result.reports.iter().any(|report| report.result.is_some()) {
        let expected =
            snapshot_id.ok_or_else(|| AppError::usage("unexpected analytical report result"))?;
        match selected {
            Some(selection) => {
                analysis::current(configuration, database, scope, selection, &expected).await?;
            }
            None => {
                insights::current_planned(
                    configuration,
                    database,
                    scope,
                    query_plan.ok_or_else(|| AppError::usage("missing saved query read plan"))?,
                    &expected,
                )
                .await?;
            }
        }
    }
    Ok(result)
}

fn validate(request: &Action, scope: insights::Scope) -> Result<(), AppError> {
    let Action::Save { definition, .. } = request else {
        return Ok(());
    };
    if definition.scope != scope {
        return Err(AppError::usage(
            "report definition scope must match the selected source",
        ));
    }
    definition.analysis_presentation.validate()?;
    if let Some(selection) = &definition.selection {
        selection.validate()?;
        if definition.analysis.is_some() {
            return Err(AppError::usage(
                "SQL source selection requires a SQL report",
            ));
        }
    }
    if let Some(chart) = &definition.chart {
        chart.validate()?;
    }
    if let Some(options) = &definition.analysis {
        analysis::validate(options)?;
    }
    Ok(())
}
