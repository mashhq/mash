//! Bounded service transport for canonical analysis and direct SQL results.
use super::{Endpoint, SharedConfig, request};
use crate::{AppError, analytics};
use serde::de::DeserializeOwned;
use std::time::{Duration, Instant};
use tracing::Instrument;

mod interpretation;
pub use interpretation::interpret;

/// Short requests answered by the service itself: queries, revisions and the
/// schema.
static CAPACITY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
/// Whole selections of history (sources and catalogs), which take seconds to
/// read and decode: kept apart so a short query is not queued behind them.
static DATASETS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
/// Requests to the server's Insights runtime, which can work for minutes: kept
/// apart so a short query is not queued behind them.
static RUNTIME_CAPACITY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub async fn source(
    config: &SharedConfig,
    input: &analytics::SourceQuery,
) -> Result<analytics::Dataset, AppError> {
    receive(
        request(config, reqwest::Method::POST, Endpoint::AnalyticsSource)?.json(input),
        256 * 1024 * 1024,
        &DATASETS,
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
        &CAPACITY,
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
        &DATASETS,
    )
    .await
}

pub async fn schema(config: &SharedConfig) -> Result<analytics::Schema, AppError> {
    receive(
        request(config, reqwest::Method::GET, Endpoint::AnalyticsSchema)?,
        1024 * 1024,
        &CAPACITY,
    )
    .await
}

pub async fn query(
    config: &SharedConfig,
    input: &analytics::Query,
) -> Result<analytics::ResultSet, AppError> {
    receive_query(
        request(config, reqwest::Method::POST, Endpoint::AnalyticsQuery)?.json(input),
        Endpoint::AnalyticsQuery,
        16_000_000,
    )
    .await
}

/// A bounded read of selected stored topics; never starts model work.
pub async fn stored_topics(
    config: &SharedConfig,
    input: &crate::insights::stored_topics::Query,
) -> Result<crate::insights::stored_topics::Result, AppError> {
    receive(
        request(config, reqwest::Method::POST, Endpoint::StoredTopics)?.json(input),
        16 * 1024 * 1024,
        &DATASETS,
    )
    .await
}

/// What a client is told when its Mash server has no Mash Insights runtime
/// to pass the request to, or that runtime does not answer.
const UPGRADE_INSIGHTS: &str = "This server could not run Insights. Upgrade the Mash server to a version with built-in Insights.";

/// The header naming how long the server's runtime may work on a request.
pub const RUNTIME_TIMEOUT_HEADER: &str = "x-mash-timeout-ms";
/// The largest answer the runtime gives, as for a local runtime's output.
pub const RUNTIME_RESPONSE_BYTES: usize = 20 * 1024 * 1024;

/// Sends one encoded runtime request to the Mash server's own Mash Insights
/// endpoint and returns its encoded answer.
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
        let _permit = RUNTIME_CAPACITY
            .acquire()
            .await
            .map_err(|_| AppError::shared("analytics transport is closed"))?;
        let mut response = request
            .timeout(wait)
            .send()
            .await
            .map_err(|_| AppError::shared("Mash analytics service is unavailable"))?;
        super::window::check(&response)?;
        if response.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE {
            return Err(AppError::configuration(UPGRADE_INSIGHTS));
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

pub async fn builder_catalog(
    config: &SharedConfig,
) -> Result<analytics::builder::Catalog, AppError> {
    receive(
        request(
            config,
            reqwest::Method::GET,
            Endpoint::AnalyticsBuilderCatalog,
        )?,
        1024 * 1024,
        &CAPACITY,
    )
    .await
}

pub async fn builder_inspect(
    config: &SharedConfig,
    input: &analytics::builder::Request,
) -> Result<analytics::builder::Inspection, AppError> {
    receive(
        request(
            config,
            reqwest::Method::POST,
            Endpoint::AnalyticsBuilderInspect,
        )?
        .json(input),
        1024 * 1024,
        &CAPACITY,
    )
    .await
}

pub async fn builder_query(
    config: &SharedConfig,
    input: &analytics::builder::Request,
) -> Result<analytics::BuilderResponse, AppError> {
    receive_query(
        request(
            config,
            reqwest::Method::POST,
            Endpoint::AnalyticsBuilderQuery,
        )?
        .json(input),
        Endpoint::AnalyticsBuilderQuery,
        input.limits.max_bytes.min(16_000_000) as usize,
    )
    .await
}

async fn receive_query<T: DeserializeOwned + Send + 'static>(
    request: reqwest::RequestBuilder,
    endpoint: Endpoint,
    maximum: usize,
) -> Result<T, AppError> {
    let span = tracing::info_span!(
        "shared_http_request",
        endpoint = endpoint.route(),
        admission = "analytics",
        trace_id = tracing::field::Empty,
        elapsed_ms = tracing::field::Empty,
        queue_ms = tracing::field::Empty,
        status = tracing::field::Empty,
        outcome = tracing::field::Empty,
    );
    let started = Instant::now();
    let request = super::correlate(request, &span);
    let result = receive(request, maximum, &CAPACITY)
        .instrument(span.clone())
        .await;
    span.record("elapsed_ms", crate::progress::milliseconds(started));
    span.record("outcome", if result.is_ok() { "success" } else { "error" });
    result
}

async fn receive<T: DeserializeOwned + Send + 'static>(
    request: reqwest::RequestBuilder,
    maximum: usize,
    capacity: &'static tokio::sync::Semaphore,
) -> Result<T, AppError> {
    receive_with(request, maximum, capacity, Duration::from_secs(125), decode).await
}

async fn receive_with<T: Send + 'static>(
    request: reqwest::RequestBuilder,
    maximum: usize,
    capacity: &'static tokio::sync::Semaphore,
    wait: Duration,
    decode: fn(&[u8], reqwest::StatusCode) -> Result<T, AppError>,
) -> Result<T, AppError> {
    tokio::time::timeout(wait, async {
        let queued = Instant::now();
        let permit = capacity
            .acquire()
            .await
            .map_err(|_| AppError::shared("analytics transport is closed"))?;
        tracing::Span::current().record("queue_ms", crate::progress::milliseconds(queued));
        let mut response = request
            .send()
            .await
            .map_err(|_| AppError::shared("Mash analytics service is unavailable"))?;
        super::window::check(&response)?;
        let status = response.status();
        tracing::Span::current().record("status", status.as_u16());
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(super::revocation::unauthorized(response).await);
        }
        let maximum = if status.is_success() {
            maximum
        } else {
            64 * 1024
        };
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| AppError::shared("Mash analytics response was interrupted"))?
        {
            if chunk.len() > maximum.saturating_sub(bytes.len()) {
                return Err(AppError::shared(
                    "Mash analytics response exceeds its byte limit",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        let span = tracing::info_span!("analytics_http_decode", bytes = bytes.len());
        crate::blocking(move || {
            let _permit = permit;
            decode(&bytes, status)
        })
        .instrument(span)
        .await
    })
    .await
    .map_err(|_| AppError::shared("Mash analytics request exceeded its time limit"))?
}

fn decode<T: DeserializeOwned>(bytes: &[u8], status: reqwest::StatusCode) -> Result<T, AppError> {
    if status.is_success() {
        return serde_json::from_slice(bytes)
            .map_err(|_| AppError::shared("Mash analytics response has an incompatible format"));
    }
    // A mistake in the request (a builder field, or SQL the database could
    // not run) and a query that ran out of its own time come back with the
    // service's explanation, which names what to change: retrying the same
    // request cannot help. Other server failures can contain database
    // details and stay generic.
    if status == reqwest::StatusCode::BAD_REQUEST
        && let Ok(error) = serde_json::from_slice::<AppError>(bytes)
        && error.error.message.len() <= 4096
    {
        match error.error.kind {
            crate::ErrorKind::Usage => return Err(AppError::usage(error.error.message)),
            crate::ErrorKind::QueryTimeout => {
                return Err(AppError::new(
                    12,
                    crate::ErrorKind::QueryTimeout,
                    error.error.message,
                    false,
                ));
            }
            _ => {}
        }
    }
    Err(AppError::shared(
        "Mash analytics request was rejected; check the query, server connection and authentication",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn analytics_sql_trace_correlates_without_logging_payloads() {
        use axum::{Json, Router, extract::State, http::HeaderMap, routing::post};
        use std::sync::{Arc, Mutex};
        use tracing::instrument::WithSubscriber;

        type Requests = Arc<Mutex<Vec<Option<String>>>>;
        let requests = Requests::default();
        let route = post(
            |State(requests): State<Requests>, headers: HeaderMap| async move {
                let trace_id = headers
                    .get(crate::observability::http::HEADER)
                    .map(|value| value.to_str().unwrap().to_owned());
                requests.lock().unwrap().push(trace_id);
                Json("analytics-response-canary")
            },
        );
        let app = Router::new()
            .route("/query", route)
            .with_state(requests.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/query", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let request = || client.post(&url).body("analytics-sql-canary");
        let (trace, dispatcher) = crate::observability::test_support::capture();
        let result = receive_query::<String>(request(), Endpoint::AnalyticsQuery, 1024)
            .with_subscriber(dispatcher)
            .await
            .unwrap();
        assert_eq!(result, "analytics-response-canary");
        receive_query::<String>(request(), Endpoint::AnalyticsQuery, 1024)
            .with_subscriber(tracing::subscriber::NoSubscriber::default())
            .await
            .unwrap();
        server.abort();
        let requests = requests.lock().unwrap();
        let trace_id = requests[0].as_deref().unwrap();
        assert!(crate::observability::http::TraceId::parse(trace_id.as_bytes()).is_some());
        assert_eq!(requests[1], None);
        let output = String::from_utf8(trace.lock().unwrap().clone()).unwrap();
        let event = output
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find(|event| {
                event["fields"]["message"] == "close"
                    && event["span"]["name"] == "shared_http_request"
            })
            .unwrap();
        assert_eq!(event["span"]["trace_id"], trace_id);
        assert_eq!(event["span"]["status"], 200);
        assert!(event["span"]["queue_ms"].as_u64().is_some());
        assert!(output.contains("analytics_http_decode"));
        assert!(!output.contains("canary"));
        assert!(!output.contains(&url));
    }

    #[test]
    fn analytics_transport_preserves_bounded_validation_guidance() {
        let encoded =
            serde_json::to_vec(&AppError::usage("model is available on messages")).unwrap();
        let error =
            decode::<analytics::ResultSet>(&encoded, reqwest::StatusCode::BAD_REQUEST).unwrap_err();
        assert_eq!(error.code, 2);
        assert_eq!(error.error.kind, crate::ErrorKind::Usage);
        assert_eq!(error.error.message, "model is available on messages");
        assert!(!error.error.retryable);
    }

    #[test]
    fn analytics_transport_reports_query_mistakes_and_time_limits_as_final() {
        for error in [
            AppError::usage("column \"provider\" does not exist (line 1, column 8)"),
            AppError::query_timeout(Duration::from_secs(10)),
        ] {
            let kind = error.error.kind;
            let message = error.error.message.clone();
            let encoded = serde_json::to_vec(&error).unwrap();
            let error = decode::<analytics::ResultSet>(&encoded, reqwest::StatusCode::BAD_REQUEST)
                .unwrap_err();
            assert_eq!(error.error.kind, kind);
            assert_eq!(error.error.message, message);
            assert!(!error.error.retryable);
        }
        // The same answer with another status is not a query mistake.
        let encoded = serde_json::to_vec(&AppError::usage("named")).unwrap();
        let error =
            decode::<analytics::ResultSet>(&encoded, reqwest::StatusCode::SERVICE_UNAVAILABLE)
                .unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::SharedIndex);
        assert!(error.error.retryable);
    }

    #[test]
    fn analytics_transport_keeps_database_failures_and_oversized_errors_generic() {
        for error in [
            AppError::database_data("private database details"),
            AppError::usage("x".repeat(4097)),
        ] {
            let encoded = serde_json::to_vec(&error).unwrap();
            let error = decode::<analytics::ResultSet>(&encoded, reqwest::StatusCode::BAD_REQUEST)
                .unwrap_err();
            assert_eq!(error.error.kind, crate::ErrorKind::SharedIndex);
            assert!(!error.error.message.contains("private database details"));
        }
    }
}
