//! Typed requests to the authenticated Mash Insights endpoint.
use super::types::ProcessRequest;
use crate::{AppError, config::ResolvedConfig};
use std::time::Duration;

/// Service-owned Prepare reads canonical source from its selectors.
pub(super) async fn prepare(
    configuration: &ResolvedConfig,
    query: mash_protocol::insights::analysis::Query,
) -> Result<mash_protocol::insights::analysis_result::Result, AppError> {
    #[derive(serde::Serialize)]
    struct Request {
        operation: &'static str,
        #[serde(flatten)]
        query: mash_protocol::insights::analysis::Query,
    }
    let timeout_ms = query.request.limits.timeout_ms;
    let input = crate::blocking(move || {
        serde_json::to_vec(&Request {
            operation: "analysis",
            query,
        })
        .map_err(|_| AppError::usage("analytics input could not be encoded"))
    })
    .await?;
    let server = crate::core::required_shared(configuration)?;
    let output =
        crate::shared::client::analytics::runtime(server, input, timeout_ms.saturating_add(30_000))
            .await?;
    let limit = Duration::from_millis(u64::from(timeout_ms));
    crate::blocking(move || mash_protocol::insights::answer(&output, Some(limit))).await
}

pub(super) async fn invoke<T: serde::de::DeserializeOwned + Send + 'static>(
    configuration: &ResolvedConfig,
    request: ProcessRequest,
    timeout_ms: u32,
) -> Result<T, AppError> {
    let input = crate::blocking(move || {
        let encoded = serde_json::to_vec(&request).map_err(|error| {
            AppError::usage(format!("analytics input could not be encoded: {error}"))
        })?;
        if encoded.len() > 257 * 1024 * 1024 {
            return Err(AppError::usage("analytics request exceeds its byte limit"));
        }
        Ok(encoded)
    })
    .await?;
    let server = crate::core::required_shared(configuration)?;
    let output =
        crate::shared::client::analytics::runtime(server, input, timeout_ms.saturating_add(30_000))
            .await?;
    let limit = Duration::from_millis(u64::from(timeout_ms));
    crate::blocking(move || mash_protocol::insights::answer(&output, Some(limit))).await
}
