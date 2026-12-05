//! Saved definitions reuse service queries and revision-checked numerical work.
use super::{Action, Reports};
use crate::{
    AppError,
    config::ResolvedConfig,
    core::insights::{self, analysis, types::ProcessRequest},
};
use std::path::Path;

pub(in crate::core::insights) async fn run(
    configuration: &ResolvedConfig,
    models: &Path,
    nodes: Option<Vec<String>>,
    request: Action,
) -> Result<Reports, AppError> {
    validate(&request, nodes.as_deref())?;
    let executable = &configuration.analytics.executable;
    let directory = super::directory(configuration);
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
            resolved_query: None,
        }
    };
    let nodes = inspected
        .reports
        .first()
        .map_or(nodes, |report| report.definition.nodes.clone());
    let dataset = if let Some(options) = &inspected.resolved_analysis {
        analysis::validate(options)?;
        Some(
            insights::source(
                configuration,
                nodes.clone(),
                Some(analysis::selection(options)?),
            )
            .await?,
        )
    } else {
        None
    };
    let query_result = if let Some(query) = &inspected.resolved_query {
        Some(insights::run_query(configuration, query.clone()).await?)
    } else {
        None
    };
    let expected = dataset
        .as_ref()
        .map(|dataset| dataset.source_revision.clone())
        .or_else(|| {
            query_result
                .as_ref()
                .map(|result| match &result.provenance {
                    insights::Provenance::Query(provenance) => provenance.source_revision.clone(),
                    insights::Provenance::Analysis(provenance) => {
                        provenance.source_revision.clone()
                    }
                })
        });
    let batch = match (&dataset, &inspected.resolved_analysis) {
        (Some(dataset), Some(options)) => {
            analysis::prepare_embeddings(configuration, models, dataset, options).await?
        }
        _ => None,
    };
    let result: Reports = insights::runtime::invoke(
        executable,
        &directory,
        ProcessRequest::Report {
            dataset,
            query_result: query_result.map(Box::new),
            request,
            embedding_batch: batch,
            resolved_analysis: inspected.resolved_analysis,
            resolved_query: inspected.resolved_query.map(Box::new),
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
            expected.ok_or_else(|| AppError::usage("unexpected analytical report result"))?;
        insights::current(configuration, nodes, &expected).await?;
    }
    Ok(result)
}

fn validate(request: &Action, nodes: Option<&[String]>) -> Result<(), AppError> {
    let Action::Save { definition, .. } = request else {
        return Ok(());
    };
    if definition.nodes.as_deref() != nodes {
        return Err(AppError::usage(
            "report definition machines must match the selected machines",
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
