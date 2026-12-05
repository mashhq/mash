//! Canonical queries use the configured authenticated history service.
use super::{Operation, Response, required_shared};
use crate::{AppError, config::ResolvedConfig};
use std::path::Path;

pub(super) async fn run(
    operation: Operation,
    configuration: &ResolvedConfig,
    models: &Path,
) -> Result<Response, AppError> {
    match operation {
        Operation::Analytics(request) => {
            super::insights::run_with_models(configuration, models, request)
                .await
                .map(Response::Analytics)
        }
        Operation::Query { request, node } => {
            crate::shared::query(required_shared(configuration)?, node.as_deref(), &request)
                .await
                .map(Response::Query)
        }
        _ => Err(AppError::internal("invalid query operation")),
    }
}
