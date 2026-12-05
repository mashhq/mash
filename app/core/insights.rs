//! Optional Mash Insights runtime. All callers share this bounded process bridge.
pub mod analysis;
#[cfg(test)]
#[path = "insights/bertopic_tests.rs"]
mod bertopic_tests;
#[cfg(test)]
mod cluster_contract_tests;
#[cfg(test)]
#[path = "insights/controls_tests.rs"]
mod controls_tests;
pub mod embeddings;
pub mod reports;
mod runtime;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod timeline_tests;
#[cfg(test)]
mod topic_quality_tests;
mod types;
use crate::{AppError, config::ResolvedConfig};
use std::path::Path;
pub use types::*;
static CAPACITY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub async fn run(
    configuration: &ResolvedConfig,
    database: &Path,
    request: Request,
) -> Result<Response, AppError> {
    run_with_models(
        configuration,
        database,
        &super::default_models_path(),
        request,
    )
    .await
}

pub async fn run_with_models(
    configuration: &ResolvedConfig,
    database: &Path,
    models: &Path,
    request: Request,
) -> Result<Response, AppError> {
    let timeout_ms = match &request {
        Request::Analysis(query) => Some(query.request.limits.timeout_ms),
        Request::Report { .. } => Some(120_000),
        _ => None,
    };
    let work = execute(configuration, database, models, request);
    match timeout_ms {
        Some(timeout_ms) => tokio::time::timeout(
            std::time::Duration::from_millis(u64::from(timeout_ms)),
            work,
        )
        .await
        .map_err(|_| AppError::usage("analysis exceeded its execution deadline"))?,
        None => work.await,
    }
}

async fn execute(
    configuration: &ResolvedConfig,
    database: &Path,
    models: &Path,
    request: Request,
) -> Result<Response, AppError> {
    let _permit = CAPACITY
        .acquire()
        .await
        .map_err(|_| AppError::internal("analytics capacity unavailable"))?;
    let executable = &configuration.analytics.executable;
    let reports_directory = reports::directory(database);
    match request {
        Request::Catalog(scope) => {
            let mut snapshot = analysis::source(
                configuration,
                database,
                scope,
                crate::analytics::Selection {
                    chats: Some(Vec::new()),
                    ..Default::default()
                },
            )
            .await?;
            let truncated = snapshot.chats.len() > 10_000;
            snapshot.chats.truncate(10_000);
            Ok(Response::Catalog(Catalog {
                sources: snapshot.sources,
                chats: snapshot.chats,
                truncated,
            }))
        }
        Request::Embeddings(input) => {
            embeddings::embed(models, configuration.embeddings.accelerated(), input)
                .await
                .map(Response::Embeddings)
        }
        Request::Analysis(query) => analysis::run(configuration, database, models, query)
            .await
            .map(|result| Response::Analysis(Box::new(result))),
        Request::Status => {
            let checked = runtime::invoke::<Schema>(
                executable,
                &reports_directory,
                types::ProcessRequest::Schema,
                10_000,
            )
            .await
            .and_then(validate_schema);
            let status = match checked {
                Ok(_) => Status {
                    available: true,
                    message: "Mash Insights is ready.".to_owned(),
                    default_scope: Scope::Local,
                    shared_available: configuration.shared.is_some(),
                },
                Err(error) => Status {
                    available: false,
                    message: error.error.message,
                    default_scope: Scope::Local,
                    shared_available: configuration.shared.is_some(),
                },
            };
            Ok(Response::Status(status))
        }
        Request::Schema => runtime::invoke(
            executable,
            &reports_directory,
            types::ProcessRequest::Schema,
            10_000,
        )
        .await
        .and_then(validate_schema)
        .map(Response::Schema),
        Request::Query(query) => {
            let result = run_query(configuration, database, query).await?;
            Ok(Response::Query(Box::new(result)))
        }
        Request::Report { scope, request } => {
            reports::run(configuration, database, models, scope, request)
                .await
                .map(|report| Response::Report(Box::new(report)))
        }
    }
}

async fn run_query(
    configuration: &ResolvedConfig,
    database: &Path,
    query: Query,
) -> Result<ResultSet, AppError> {
    validate(&query)?;
    let executable = &configuration.analytics.executable;
    let reports_directory = reports::directory(database);
    let scope = query.scope;
    let plan: crate::analytics::ReadPlan = runtime::invoke(
        executable,
        &reports_directory,
        types::ProcessRequest::Plan {
            sql: query.sql.clone(),
            parameters: query.parameters.clone(),
            selection: query.selection.clone(),
            limits: query.limits.clone(),
        },
        query.limits.timeout_ms,
    )
    .await?;
    let snapshot = source_planned(configuration, database, scope, plan.clone()).await?;
    let snapshot_id = snapshot.snapshot_id.clone();
    let timeout = query.limits.timeout_ms;
    let result = runtime::invoke(
        executable,
        &reports_directory,
        types::ProcessRequest::Query { snapshot, query },
        timeout,
    )
    .await?;
    current_planned(configuration, database, scope, plan, &snapshot_id).await?;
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

pub async fn source(
    configuration: &ResolvedConfig,
    database: &Path,
    scope: Scope,
) -> Result<crate::analytics::Snapshot, AppError> {
    source_scoped(configuration, database, scope, None).await
}

pub async fn source_planned(
    configuration: &ResolvedConfig,
    database: &Path,
    scope: Scope,
    plan: crate::analytics::ReadPlan,
) -> Result<crate::analytics::Snapshot, AppError> {
    plan.validate()?;
    if scope == Scope::Shared {
        return crate::shared::client::analytics::source_planned(
            super::required_shared(configuration)?,
            &plan,
        )
        .await;
    }
    let database = database.to_path_buf();
    let node = configuration
        .shared
        .as_ref()
        .map_or_else(|| "local".to_owned(), |shared| shared.node_id.clone());
    let policy = configuration.redaction.output();
    crate::blocking(move || crate::analytics::snapshot_planned(&database, &node, policy, &plan))
        .await
}

async fn current_planned(
    configuration: &ResolvedConfig,
    database: &Path,
    scope: Scope,
    plan: crate::analytics::ReadPlan,
    expected: &str,
) -> Result<(), AppError> {
    let snapshot = source_planned(configuration, database, scope, plan).await?;
    validate_current(&snapshot.snapshot_id, expected)
}

pub async fn source_scoped(
    configuration: &ResolvedConfig,
    database: &Path,
    scope: Scope,
    selection: Option<crate::analytics::SnapshotScope>,
) -> Result<crate::analytics::Snapshot, AppError> {
    if let Some(selection) = &selection {
        selection.validate()?;
    }
    if scope == Scope::Shared {
        if let Some(selection) = selection {
            return crate::shared::client::analytics::source_scoped(
                super::required_shared(configuration)?,
                &selection,
            )
            .await;
        }
        return crate::shared::client::analytics::source(super::required_shared(configuration)?)
            .await;
    }
    let database = database.to_path_buf();
    let node = configuration
        .shared
        .as_ref()
        .map_or_else(|| "local".to_owned(), |shared| shared.node_id.clone());
    let policy = configuration.redaction.output();
    crate::blocking(move || match selection {
        Some(selection) => crate::analytics::snapshot_scoped(&database, &node, policy, &selection),
        None => crate::analytics::snapshot(&database, &node, policy),
    })
    .await
}

#[cfg(test)]
async fn current(
    configuration: &ResolvedConfig,
    database: &Path,
    scope: Scope,
    expected: &str,
) -> Result<(), AppError> {
    current_scoped(configuration, database, scope, None, expected).await
}

#[cfg(test)]
async fn current_scoped(
    configuration: &ResolvedConfig,
    database: &Path,
    scope: Scope,
    selection: Option<crate::analytics::SnapshotScope>,
    expected: &str,
) -> Result<(), AppError> {
    let snapshot = source_scoped(configuration, database, scope, selection).await?;
    validate_current(&snapshot.snapshot_id, expected)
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
