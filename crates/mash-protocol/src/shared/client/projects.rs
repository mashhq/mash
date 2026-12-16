//! Typed project operations against the canonical service.
use super::{Endpoint, post};
use crate::{AppError, config::SharedConfig, projects};

pub async fn list(
    config: &SharedConfig,
    request: &projects::List,
) -> Result<projects::Listing, AppError> {
    post(config, Endpoint::Projects, request).await
}

/// Tell the service where this client is; it answers with the project.
pub async fn observe(
    config: &SharedConfig,
    place: &projects::Place,
) -> Result<projects::Observed, AppError> {
    post(config, Endpoint::ProjectObserve, place).await
}

pub async fn change(
    config: &SharedConfig,
    change: &projects::Change,
) -> Result<projects::Changed, AppError> {
    post(config, Endpoint::ProjectChange, change).await
}
