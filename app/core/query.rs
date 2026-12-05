//! Canonical read-only query dispatch.
use super::{Operation, Response, required_shared};
use crate::{AppError, config::ResolvedConfig};
use std::path::Path;
pub(super) async fn run(
    operation: Operation,
    configuration: &ResolvedConfig,
    database: &Path,
    models: &Path,
) -> Result<Response, AppError> {
    match operation {
        Operation::AnalyticsSource {
            shared,
            scope: Some(selection),
            ..
        } => {
            let scope = if shared {
                super::insights::Scope::Shared
            } else {
                super::insights::Scope::Local
            };
            super::insights::source_scoped(configuration, database, scope, Some(selection))
                .await
                .map(Response::AnalyticsSource)
        }
        Operation::Analytics(request) => {
            super::insights::run_with_models(configuration, database, models, request)
                .await
                .map(Response::Analytics)
        }
        Operation::AnalyticsSource {
            shared,
            selection: Some(selection),
            scope: None,
        } => {
            let scope = if shared {
                super::insights::Scope::Shared
            } else {
                super::insights::Scope::Local
            };
            super::insights::analysis::source(configuration, database, scope, selection)
                .await
                .map(Response::AnalyticsSource)
        }
        Operation::AnalyticsSource {
            shared,
            selection: None,
            scope: None,
        } => {
            if shared {
                return crate::shared::client::analytics::source(required_shared(configuration)?)
                    .await
                    .map(Response::AnalyticsSource);
            }
            let database = database.to_path_buf();
            let node = configuration
                .shared
                .as_ref()
                .map_or_else(|| "local".to_owned(), |shared| shared.node_id.clone());
            let policy = configuration.redaction.output();
            crate::blocking(move || crate::analytics::snapshot(&database, &node, policy))
                .await
                .map(Response::AnalyticsSource)
        }
        Operation::QuerySilver {
            sql,
            limit,
            timeout_seconds,
        } => {
            let database = database.to_path_buf();
            crate::blocking(move || {
                crate::silver_query::run(
                    &database,
                    &sql,
                    limit,
                    std::time::Duration::from_secs(timeout_seconds),
                )
            })
            .await
            .map(Response::Query)
        }
        Operation::QueryShared { request, node } => {
            let config = required_shared(configuration)?;
            crate::shared::query(config, node.as_deref(), &request)
                .await
                .map(Response::Query)
        }
        Operation::QueryStructured {
            request,
            timeout_seconds,
        } => {
            let database = database.to_path_buf();
            crate::blocking(move || {
                crate::silver_query::run_request(
                    &database,
                    &request,
                    std::time::Duration::from_secs(timeout_seconds),
                )
            })
            .await
            .map(Response::Query)
        }
        _ => Err(AppError::internal("invalid query operation")),
    }
}
