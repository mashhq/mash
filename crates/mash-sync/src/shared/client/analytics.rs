//! Bounded service transport for canonical analysis and direct SQL results.
use super::{Endpoint, SharedConfig, request};
use crate::{AppError, history::analytics};
use serde::de::DeserializeOwned;
use std::time::Duration;

static CAPACITY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub async fn source(
    config: &SharedConfig,
    input: &analytics::SourceQuery,
) -> Result<analytics::Dataset, AppError> {
    receive(
        request(config, reqwest::Method::POST, Endpoint::AnalyticsSource)?.json(input),
        256 * 1024 * 1024,
    )
    .await
}

pub async fn revision(
    config: &SharedConfig,
    input: &analytics::RevisionQuery,
) -> Result<analytics::Revision, AppError> {
    receive(
        request(config, reqwest::Method::POST, Endpoint::AnalyticsRevision)?.json(input),
        1024 * 1024,
    )
    .await
}

pub async fn catalog(
    config: &SharedConfig,
    input: &analytics::RevisionQuery,
) -> Result<analytics::Catalog, AppError> {
    receive(
        request(config, reqwest::Method::POST, Endpoint::AnalyticsCatalog)?.json(input),
        256 * 1024 * 1024,
    )
    .await
}

pub async fn schema(config: &SharedConfig) -> Result<analytics::Schema, AppError> {
    receive(
        request(config, reqwest::Method::GET, Endpoint::AnalyticsSchema)?,
        1024 * 1024,
    )
    .await
}

pub async fn query(
    config: &SharedConfig,
    input: &analytics::Query,
) -> Result<analytics::ResultSet, AppError> {
    receive(
        request(config, reqwest::Method::POST, Endpoint::AnalyticsQuery)?.json(input),
        16_000_000,
    )
    .await
}

/// The header naming how long the server's runtime may work on a request.
pub const RUNTIME_TIMEOUT_HEADER: &str = "x-mash-timeout-ms";
/// The largest answer the runtime gives, as for a local runtime's output.
pub const RUNTIME_RESPONSE_BYTES: usize = 20 * 1024 * 1024;

/// Sends one encoded runtime request to the Mash server's own Mash Insights
/// runtime and returns its encoded answer, for a client with no local runtime.
pub async fn runtime(
    config: &SharedConfig,
    input: Vec<u8>,
    timeout_ms: u32,
) -> Result<Vec<u8>, AppError> {
    let request = request(config, reqwest::Method::POST, Endpoint::AnalyticsRuntime)?
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(RUNTIME_TIMEOUT_HEADER, timeout_ms)
        .body(input);
    let wait = Duration::from_millis(u64::from(timeout_ms)) + Duration::from_secs(30);
    tokio::time::timeout(wait, async {
        let _permit = CAPACITY
            .acquire()
            .await
            .map_err(|_| AppError::shared("analytics transport is closed"))?;
        let mut response = request
            .timeout(wait)
            .send()
            .await
            .map_err(|_| AppError::shared("Mash analytics service is unavailable"))?;
        if response.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE {
            return Err(AppError::configuration(
                "This Mash server has no Mash Insights runtime. Start the insights service in its Compose stack, or set [analytics].executable to a local mash-insights",
            ));
        }
        if !response.status().is_success() {
            return Err(AppError::shared(
                "Mash Insights request was rejected; check the server connection and authentication",
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| AppError::shared("Mash Insights response was interrupted"))?
        {
            if chunk.len() > RUNTIME_RESPONSE_BYTES.saturating_sub(bytes.len()) {
                return Err(AppError::shared(
                    "Mash Insights response exceeds its byte limit",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    })
    .await
    .map_err(|_| AppError::shared("Mash Insights request exceeded its time limit"))?
}

async fn receive<T: DeserializeOwned + Send + 'static>(
    request: reqwest::RequestBuilder,
    maximum: usize,
) -> Result<T, AppError> {
    tokio::time::timeout(Duration::from_secs(125), async {
        let permit = CAPACITY.acquire().await.map_err(|_| AppError::shared("analytics transport is closed"))?;
        let mut response = request.send().await.map_err(|_| AppError::shared("Mash analytics service is unavailable"))?;
        if !response.status().is_success() {
            return Err(AppError::shared("Mash analytics request was rejected; check the query, server connection and authentication"));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| AppError::shared("Mash analytics response was interrupted"))? {
            if chunk.len() > maximum.saturating_sub(bytes.len()) {
                return Err(AppError::shared("Mash analytics response exceeds its byte limit"));
            }
            bytes.extend_from_slice(&chunk);
        }
        crate::blocking(move || {
            let _permit = permit;
            serde_json::from_slice(&bytes).map_err(|_| AppError::shared("Mash analytics response has an incompatible format"))
        }).await
    }).await.map_err(|_| AppError::shared("Mash analytics request exceeded its time limit"))?
}
