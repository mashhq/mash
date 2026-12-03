//! Optional Mash Insights runtime. All callers share this bounded process bridge.
pub mod reports;
mod runtime;
#[cfg(test)]
mod tests;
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
    let _permit = CAPACITY
        .acquire()
        .await
        .map_err(|_| AppError::internal("analytics capacity unavailable"))?;
    let executable = &configuration.analytics.executable;
    let reports_directory = reports::directory(database);
    match request {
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
            validate(&query)?;
            let scope = query.scope;
            let snapshot = source(configuration, database, scope).await?;
            let snapshot_id = snapshot.snapshot_id.clone();
            let timeout = query.limits.timeout_ms;
            let result = runtime::invoke(
                executable,
                &reports_directory,
                types::ProcessRequest::Query { snapshot, query },
                timeout,
            )
            .await?;
            current(configuration, database, scope, &snapshot_id).await?;
            Ok(Response::Query(Box::new(result)))
        }
        Request::Report { scope, request } => {
            if let reports::Action::Save { definition, .. } = &request
                && definition.scope != scope
            {
                return Err(AppError::usage(
                    "report definition scope must match the selected source",
                ));
            }
            let snapshot = source(configuration, database, scope).await?;
            let snapshot_id = snapshot.snapshot_id.clone();
            let result: reports::Reports = runtime::invoke(
                executable,
                &reports_directory.join(scope.name()),
                types::ProcessRequest::Report { snapshot, request },
                120_000,
            )
            .await?;
            if result.reports.iter().any(|report| report.result.is_some()) {
                current(configuration, database, scope, &snapshot_id).await?;
            }
            Ok(Response::Report(result))
        }
    }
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
    if scope == Scope::Shared {
        return crate::shared::client::analytics::source(super::required_shared(configuration)?)
            .await;
    }
    let database = database.to_path_buf();
    let node = configuration
        .shared
        .as_ref()
        .map_or_else(|| "local".to_owned(), |shared| shared.node_id.clone());
    let policy = configuration.redaction.output();
    crate::blocking(move || crate::analytics::snapshot(&database, &node, policy)).await
}

async fn current(
    configuration: &ResolvedConfig,
    database: &Path,
    scope: Scope,
    expected: &str,
) -> Result<(), AppError> {
    if source(configuration, database, scope).await?.snapshot_id != expected {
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
