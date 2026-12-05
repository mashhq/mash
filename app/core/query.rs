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
            plan,
            scope: selection_scope,
            selection,
        } => {
            let scope = if shared {
                super::insights::Scope::Shared
            } else {
                super::insights::Scope::Local
            };
            let snapshot = match (plan, selection_scope, selection) {
                (Some(plan), _, _) => {
                    super::insights::source_planned(configuration, database, scope, plan).await
                }
                (_, Some(selection), _) => {
                    super::insights::source_scoped(configuration, database, scope, Some(selection))
                        .await
                }
                (_, _, Some(selection)) => {
                    super::insights::analysis::source(configuration, database, scope, selection)
                        .await
                }
                (None, None, None) => super::insights::source(configuration, database, scope).await,
            };
            snapshot.map(Response::AnalyticsSource)
        }
        Operation::Analytics(request) => {
            super::insights::run_with_models(configuration, database, models, request)
                .await
                .map(Response::Analytics)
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
