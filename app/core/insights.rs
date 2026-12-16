//! Optional Mash Insights runtime. All callers share this bounded process bridge.
pub mod analysis;
#[cfg(test)]
#[path = "insights/bertopic_tests.rs"]
mod bertopic_tests;
pub mod builder;
#[cfg(test)]
mod builder_tests;
#[cfg(test)]
mod cluster_contract_tests;
#[cfg(test)]
#[path = "insights/controls_tests.rs"]
mod controls_tests;
#[cfg(test)]
mod deadline_tests;
pub mod document_charts;
pub mod document_lookups;
pub mod document_sections;
#[cfg(test)]
mod document_sections_tests;
pub mod documents;
pub mod embeddings;
pub mod forget;
mod readiness;
pub mod reflection;
#[cfg(test)]
#[path = "insights/reflection_tests.rs"]
mod reflection_tests;
pub mod reports;
mod runtime;
#[cfg(test)]
mod service_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod timeline_tests;
#[cfg(test)]
mod topic_quality_tests;
mod types;
use crate::shared::client::analytics as client;
use crate::{AppError, config::ResolvedConfig};
pub use readiness::ANSWERS;
use std::path::Path;
pub use types::*;
/// Insights work, which can take minutes in the runtime: at most two at once.
/// A SQL query with no chart is answered by the service alone, within its own
/// short deadline, so it does not wait behind them (`needs_capacity`).
static CAPACITY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub async fn run(configuration: &ResolvedConfig, request: Request) -> Result<Response, AppError> {
    run_with_models(configuration, &super::default_models_path(), request).await
}

pub async fn run_with_models(
    configuration: &ResolvedConfig,
    models: &Path,
    request: Request,
) -> Result<Response, AppError> {
    let limit = Limit::of(&request);
    tokio::time::timeout(limit.wait(), execute(configuration, models, request))
        .await
        .map_err(|_| limit.exceeded())?
}

/// How long a request may run, and whether its caller chose that time.
#[derive(Clone, Copy)]
struct Limit {
    time: std::time::Duration,
    chosen: bool,
}

/// How much longer than a chosen limit to wait for the service's or the
/// runtime's own answer, which says the same and stops the work there.
const ANSWER_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

impl Limit {
    fn of(request: &Request) -> Self {
        let (milliseconds, chosen) = match request {
            Request::Analysis(query) => (query.request.limits.timeout_ms, true),
            Request::Query(query) => (query.limits.timeout_ms, true),
            Request::BuilderQuery(query) => (query.request.limits.timeout_ms, true),
            Request::Report { .. }
            | Request::ReflectionSave(_)
            | Request::ReflectionPrompts(_)
            | Request::ReflectionScored(_)
            | Request::DocumentRead(_)
            | Request::DocumentLookup(_)
            | Request::DocumentChart(_)
            | Request::DocumentSection(_) => (120_000, false),
            _ => (30_000, false),
        };
        Self {
            time: std::time::Duration::from_millis(u64::from(milliseconds)),
            chosen,
        }
    }

    fn wait(self) -> std::time::Duration {
        if self.chosen {
            self.time + ANSWER_GRACE
        } else {
            self.time
        }
    }

    /// A chosen limit can be raised; a fixed one cannot.
    fn exceeded(self) -> AppError {
        if self.chosen {
            return AppError::query_timeout(self.time);
        }
        AppError::new(
            12,
            crate::ErrorKind::QueryTimeout,
            format!(
                "the analysis did not finish within its {} s time limit and was stopped; this limit is fixed, so narrow its period or machines",
                self.time.as_secs_f64()
            ),
            false,
        )
    }
}

async fn execute(
    configuration: &ResolvedConfig,
    models: &Path,
    request: Request,
) -> Result<Response, AppError> {
    let _permit = if needs_capacity(&request) {
        Some(
            CAPACITY
                .acquire()
                .await
                .map_err(|_| AppError::internal("analytics capacity unavailable"))?,
        )
    } else {
        None
    };
    match request {
        Request::DocumentChart(request) => document_charts::run(configuration, models, *request)
            .await
            .map(|result| Response::DocumentChart(Box::new(result))),
        Request::DocumentLookup(request) => document_lookups::run(configuration, *request)
            .await
            .map(|result| Response::DocumentLookup(Box::new(result))),
        Request::DocumentRead(prepared) => document_sections::read(configuration, *prepared)
            .await
            .map(|page| Response::DocumentRead(Box::new(page))),
        Request::DocumentSection(request) => document_sections::write(configuration, *request)
            .await
            .map(|section| Response::DocumentSection(Box::new(section))),
        Request::Catalog { nodes } => client::catalog(
            super::required_shared(configuration)?,
            &crate::analytics::RevisionQuery { nodes },
        )
        .await
        .map(Response::Catalog),
        Request::Source { nodes, selection } => {
            source(configuration, nodes, selection.map(|selection| *selection))
                .await
                .map(|dataset| Response::Source(Box::new(dataset)))
        }
        Request::Revision { nodes } => client::revision(
            super::required_shared(configuration)?,
            &crate::analytics::RevisionQuery { nodes },
        )
        .await
        .map(Response::Revision),
        Request::Embeddings(input) => {
            embeddings::embed(models, configuration.embeddings.accelerated(), input)
                .await
                .map(Response::Embeddings)
        }
        Request::Analysis(query) => analysis::run(configuration, models, *query)
            .await
            .map(|result| Response::Analysis(Box::new(result))),
        Request::Status => {
            let status = match revision(configuration, None).await {
                Ok(_) => Status {
                    available: true,
                    message: "Mash Insights is ready.".into(),
                },
                Err(error) => Status {
                    available: false,
                    message: error.error.message,
                },
            };
            Ok(Response::Status(status))
        }
        Request::Schema => client::schema(super::required_shared(configuration)?)
            .await
            .and_then(validate_schema)
            .map(Response::Schema),
        Request::Query(query) => run_query(configuration, *query)
            .await
            .map(|result| Response::Query(Box::new(result))),
        Request::BuilderCatalog => builder::catalog(configuration)
            .await
            .map(Response::BuilderCatalog),
        Request::BuilderInspect(query) => builder::inspect(configuration, &query)
            .await
            .map(|result| Response::BuilderInspect(Box::new(result))),
        Request::BuilderQuery(query) => builder::run(configuration, *query)
            .await
            .map(|result| Response::BuilderQuery(Box::new(result))),
        Request::Report { nodes, request } => reports::run(configuration, models, nodes, request)
            .await
            .map(|report| Response::Report(Box::new(report))),
        Request::Document(request) => documents::run(configuration, request)
            .await
            .map(|result| Response::Document(Box::new(result))),
        Request::ReflectionSave(request) => reflection::save(configuration, *request)
            .await
            .map(|reflection| Response::Reflection(Box::new(reflection))),
        Request::ReflectionPrompts(request) => reflection::prompts(configuration, *request)
            .await
            .map(|candidates| Response::ReflectionPrompts(Box::new(candidates))),
        Request::ReflectionScored(request) => reflection::scored(configuration, *request)
            .await
            .map(|reflection| Response::Reflection(Box::new(reflection))),
    }
}

/// Whether a request waits for [`CAPACITY`]: everything but a SQL or builder
/// query with no chart, which never reaches the runtime. Its deadline counts
/// the wait, and a month's reflection reads hold both places for seconds each.
fn needs_capacity(request: &Request) -> bool {
    match request {
        Request::Query(query) => query.chart.is_some(),
        Request::BuilderQuery(query) => query.chart.is_some(),
        _ => true,
    }
}

async fn run_query(configuration: &ResolvedConfig, query: Query) -> Result<ResultSet, AppError> {
    validate(&query)?;
    let nodes = query.nodes.clone();
    let result = crate::shared::client::analytics::query(
        super::required_shared(configuration)?,
        &crate::analytics::Query {
            nodes: query.nodes,
            selection: query.selection,
            sql: query.sql,
            parameters: query.parameters,
            limits: query.limits.clone(),
        },
    )
    .await?;
    render_query(configuration, nodes, result, query.chart, query.limits).await
}

async fn render_query(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    result: crate::analytics::ResultSet,
    chart: Option<Chart>,
    limits: Limits,
) -> Result<ResultSet, AppError> {
    let expected = result.provenance.source_revision.clone();
    let result = ResultSet {
        columns: result.columns,
        rows: result.rows,
        truncated: result.truncated,
        provenance: Provenance::Query(Box::new(result.provenance)),
        visualization: None,
        warnings: result.warnings,
    };
    let Some(chart) = chart else {
        return Ok(result);
    };
    let result = runtime::invoke(
        configuration,
        types::ProcessRequest::Chart {
            result,
            chart,
            limits: limits.clone(),
        },
        limits.timeout_ms,
    )
    .await?;
    current(configuration, nodes, &expected).await?;
    Ok(result)
}

fn validate_schema(schema: Schema) -> Result<Schema, AppError> {
    if schema.format_version != 1 {
        return Err(AppError::usage(
            "Mash Insights returned an unsupported schema version",
        ));
    }
    Ok(schema)
}

/// Rung 2 of a question, in the runtime.
pub(crate) async fn question_patterns(
    configuration: &ResolvedConfig,
    input: crate::core::questions::patterns::Input,
) -> Result<crate::core::questions::patterns::Output, AppError> {
    let _permit = CAPACITY
        .acquire()
        .await
        .map_err(|_| AppError::internal("analytics capacity unavailable"))?;
    runtime::invoke(
        configuration,
        types::ProcessRequest::QuestionPatterns(input),
        60_000,
    )
    .await
}

/// List, save, delete or find the person's saved questions, in the
/// runtime's report storage.
pub(crate) async fn question_methods(
    configuration: &ResolvedConfig,
    request: crate::core::questions::saved::Action,
) -> Result<crate::core::questions::saved::Methods, AppError> {
    runtime::invoke(
        configuration,
        types::ProcessRequest::QuestionMethods { request },
        30_000,
    )
    .await
}

pub async fn source(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    selection: Option<crate::analytics::Selection>,
) -> Result<crate::analytics::Dataset, AppError> {
    if let Some(selection) = &selection {
        selection.validate()?;
    }
    crate::shared::client::analytics::source(
        super::required_shared(configuration)?,
        &crate::analytics::SourceQuery { nodes, selection },
    )
    .await
}

pub async fn revision(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
) -> Result<String, AppError> {
    crate::shared::client::analytics::revision(
        super::required_shared(configuration)?,
        &crate::analytics::RevisionQuery { nodes },
    )
    .await
    .map(|revision| revision.source_revision)
}

async fn current(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    expected: &str,
) -> Result<(), AppError> {
    validate_current(&revision(configuration, nodes).await?, expected)
}

fn validate_current(actual: &str, expected: &str) -> Result<(), AppError> {
    if actual != expected {
        return Err(AppError::new(
            9,
            crate::ErrorKind::SourceChanged,
            "History changed while this analysis was running. Run it again for current results.",
            false,
        ));
    }
    Ok(())
}

fn validate(query: &Query) -> Result<(), AppError> {
    if let Some(selection) = &query.selection {
        selection.validate()?;
    }
    if let Some(chart) = &query.chart {
        chart.validate()?;
    }
    if query.sql.is_empty()
        || query.sql.len() > 100_000
        || query.parameters.len() > 1000
        || !(1..=100_000).contains(&query.limits.max_rows)
        || !(1024..=16_000_000).contains(&query.limits.max_bytes)
        || !(1..=120_000).contains(&query.limits.timeout_ms)
    {
        return Err(AppError::usage(
            "analytics query exceeds the statement, parameter, row, byte, or time limit",
        ));
    }
    Ok(())
}
