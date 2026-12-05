use super::{Endpoint, SharedConfig, request};
use crate::AppError;

/// A bounded, single-attempt snapshot read of the caller's authenticated group.
pub async fn source(config: &SharedConfig) -> Result<mash_storage::analytics::Snapshot, AppError> {
    receive(request(
        config,
        reqwest::Method::GET,
        Endpoint::AnalyticsSource,
    )?)
    .await
}

/// Selected dialogue uses the same authenticated group and canonical reader.
pub async fn source_selected(
    config: &SharedConfig,
    selection: &mash_storage::analytics::Selection,
) -> Result<mash_storage::analytics::Snapshot, AppError> {
    selection.validate()?;
    receive(request(config, reqwest::Method::POST, Endpoint::AnalyticsSource)?.json(selection))
        .await
}

async fn receive(
    request: reqwest::RequestBuilder,
) -> Result<mash_storage::analytics::Snapshot, AppError> {
    let mut response = request
        .send()
        .await
        .map_err(|_| AppError::shared("shared analytics source is unavailable"))?
        .error_for_status()
        .map_err(|_| {
            AppError::shared(
                "shared analytics source was rejected; check server version and authentication",
            )
        })?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| AppError::shared("shared analytics source was interrupted"))?
    {
        if bytes.len() + chunk.len() > 256 * 1024 * 1024 {
            return Err(AppError::shared(
                "shared analytics source exceeds the complete-snapshot byte limit",
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    crate::blocking(move || {
        serde_json::from_slice(&bytes)
            .map_err(|_| AppError::shared("shared analytics source has an incompatible format"))
    })
    .await
}

pub async fn source_scoped(
    config: &SharedConfig,
    scope: &mash_storage::analytics::SnapshotScope,
) -> Result<mash_storage::analytics::Snapshot, AppError> {
    scope.validate()?;
    receive(request(config, reqwest::Method::POST, Endpoint::AnalyticsScope)?.json(scope)).await
}

pub async fn source_planned(
    config: &SharedConfig,
    plan: &mash_storage::analytics::ReadPlan,
) -> Result<mash_storage::analytics::Snapshot, AppError> {
    plan.validate()?;
    receive(request(config, reqwest::Method::POST, Endpoint::AnalyticsPlan)?.json(plan)).await
}
