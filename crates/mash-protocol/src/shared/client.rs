//! Authenticated pooled HTTP transport; the typed endpoints are in [`reads`].
use super::protocol;
use crate::{AppError, config::SharedConfig};
use serde::Serialize;
use std::{sync::LazyLock, time::Duration};
use tokio::sync::{Semaphore, SemaphorePermit};
pub mod analytics;
pub mod annotations;
pub mod archive;
pub mod assistant;
mod body;
pub mod caller;
mod contexts;
pub mod graph;
pub mod ingestion;
pub mod projects;
mod query_error;
mod reads;
pub mod records;
pub mod report_writing;
mod revocation;
pub mod usage;
pub use reads::{
    catalog, chapters, chat_page, clear_usage, coverage, events, fingerprints, forget, freshness,
    get_record, list_chats, list_records, log_question, query, query_with_token, question_feedback,
    references, view,
};
pub mod window;
pub(super) use contexts::read as context_batch;
pub(crate) use revocation::unauthorized as unauthorized_answer;
pub use revocation::{freshness_with_token, revoked_credential};
#[cfg(test)]
mod retry_tests;

struct Admission {
    interactive: Semaphore,
    bulk: Semaphore,
    usage: Semaphore,
}

impl Admission {
    const fn new(interactive: usize, bulk: usize) -> Self {
        Self {
            interactive: Semaphore::const_new(interactive),
            bulk: Semaphore::const_new(bulk),
            usage: Semaphore::const_new(1),
        }
    }
}

// Preserve the existing eight-way context retrieval budget. Bulk work cannot
// consume those slots, and queued readers do not buffer response bodies.
static ADMISSION: Admission = Admission::new(8, 1);

/// What the service's own retryable 503 says: its mutation capacity, wait
/// queue or database connections are taken.
const BUSY: &str = "Mash service mutation capacity is busy; inspect `mash status` activity for the active node, phase and progress before retrying";
/// What any other 503 says, such as a proxy's for a service that is down.
const UNAVAILABLE: &str = "Mash service is unavailable or its mutation capacity is busy; inspect `mash status` activity for the active node, phase and progress before retrying";

/// What the service says when its history database cancelled a statement at
/// its time limit.
const STATEMENT_LIMIT: &str = "Mash service's history database stopped a statement at its time limit, usually because its disk is busy or another write held this machine's lock; retry later";

/// Whether the service itself answered that it is busy. Only an upload that
/// the service resolves from its receipt is resent on this answer.
pub(super) fn busy(error: &AppError) -> bool {
    error.error.kind == crate::ErrorKind::SharedIndex && error.error.message == BUSY
}

mod endpoints;
pub use endpoints::Endpoint;

// Keep the transport pool alive across MCP calls and watch refreshes. Identity
// headers belong to each request so configuration/token changes cannot retain
// another node's credentials in a cached client.
fn http_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .gzip(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(super::BULK_TIMEOUT)
}

static HTTP_CLIENT: LazyLock<Result<reqwest::Client, reqwest::Error>> =
    LazyLock::new(|| http_builder().build());
static USAGE_CLIENT: LazyLock<Result<reqwest::Client, reqwest::Error>> =
    LazyLock::new(|| http_builder().no_proxy().build());

pub(super) fn request(
    config: &SharedConfig,
    method: reqwest::Method,
    endpoint: Endpoint,
) -> Result<reqwest::RequestBuilder, AppError> {
    let token = config.required_token()?;
    request_with_token(config, method, endpoint, &token)
}

fn request_with_token(
    config: &SharedConfig,
    method: reqwest::Method,
    endpoint: Endpoint,
    token: &str,
) -> Result<reqwest::RequestBuilder, AppError> {
    let mut headers = reqwest::header::HeaderMap::new();
    let mut authorization = reqwest::header::HeaderValue::from_str(&format!("Bearer {token}"))
        .map_err(|_| AppError::shared("invalid API token"))?;
    authorization.set_sensitive(true);
    headers.insert(reqwest::header::AUTHORIZATION, authorization);
    for (key, value) in [
        ("x-mash-group", &config.group_id),
        ("x-mash-node", &config.node_id),
    ] {
        headers.insert(
            key,
            reqwest::header::HeaderValue::from_str(value)
                .map_err(|_| AppError::shared("invalid API identity"))?,
        );
    }
    headers.insert(
        protocol::SUBAGENT_MARKERS_HEADER,
        reqwest::header::HeaderValue::from_static("1"),
    );
    window::insert(&mut headers);
    caller::insert(&mut headers);
    let client = if endpoint.usage_delivery() {
        &USAGE_CLIENT
    } else {
        &HTTP_CLIENT
    }
    .as_ref()
    .map_err(|_| AppError::shared("could not configure HTTP client"))?;
    Ok(client
        .request(
            method,
            format!(
                "{}/v1/{}",
                config.api_url.trim_end_matches('/'),
                endpoint.route()
            ),
        )
        .headers(headers)
        .timeout(endpoint.timeout()))
}
/// The server a request goes to, as `host:port`, so an error can name it.
fn server_name(request: &reqwest::RequestBuilder) -> String {
    let url = request.try_clone().and_then(|copy| copy.build().ok());
    url.as_ref()
        .map(reqwest::Request::url)
        .and_then(|url| {
            Some(format!(
                "{}:{}",
                url.host_str()?,
                url.port_or_known_default()?
            ))
        })
        .unwrap_or_else(|| "its configured address".to_owned())
}

fn timed_out(server: &str) -> AppError {
    AppError::shared(format!(
        "the Mash service at {server} did not answer in time; it may be busy, so try again shortly"
    ))
}

pub async fn response<T: serde::de::DeserializeOwned + Send + 'static>(
    request: reqwest::RequestBuilder,
    endpoint: Endpoint,
) -> Result<T, AppError> {
    response_admitted(request, endpoint, &ADMISSION).await
}

async fn response_admitted<T: serde::de::DeserializeOwned + Send + 'static>(
    request: reqwest::RequestBuilder,
    endpoint: Endpoint,
    admission: &'static Admission,
) -> Result<T, AppError> {
    use tracing::Instrument;
    let server = server_name(&request);
    let span = tracing::info_span!(
        "shared_http_request",
        trace_id = tracing::field::Empty,
        status = tracing::field::Empty,
        outcome = tracing::field::Empty,
        elapsed_ms = tracing::field::Empty,
        queue_ms = tracing::field::Empty,
        endpoint = endpoint.route(),
        retry_attempt = tracing::field::Empty,
        admission = if endpoint.bulk() {
            "bulk"
        } else {
            "interactive"
        },
    );
    let request = correlate(request, &span);
    async {
        let started = std::time::Instant::now();
        let mut admitted = false;
        let result = tokio::time::timeout(endpoint.timeout(), async {
            let permit = endpoint
                .capacity(admission)
                .acquire()
                .await
                .map_err(|_| AppError::shared("Mash service HTTP admission is unavailable"))?;
            admitted = true;
            tracing::Span::current().record("queue_ms", crate::progress::milliseconds(started));
            // Keep transport/retry state off the nested CLI/MCP indexing future.
            Box::pin(response_inner(request, endpoint, permit, &server)).await
        })
        .await
        .unwrap_or_else(|_| Err(timed_out(&server)));
        if !admitted {
            tracing::Span::current().record("queue_ms", crate::progress::milliseconds(started));
        }
        tracing::Span::current().record("elapsed_ms", crate::progress::milliseconds(started));
        tracing::Span::current()
            .record("outcome", if result.is_ok() { "success" } else { "error" });
        result
    }
    .instrument(span)
    .await
}

fn correlate(request: reqwest::RequestBuilder, span: &tracing::Span) -> reqwest::RequestBuilder {
    if !span.is_disabled()
        && let Some(id) = crate::observability::http::TraceId::generate()
    {
        span.record("trace_id", id.as_str());
        return request.header(crate::observability::http::HEADER, id.as_str());
    }
    request
}

#[expect(
    clippy::too_many_lines,
    reason = "keeps bounded retries and endpoint-specific HTTP error handling together"
)]
async fn response_inner<T: serde::de::DeserializeOwned + Send + 'static>(
    mut request: reqwest::RequestBuilder,
    endpoint: Endpoint,
    permit: SemaphorePermit<'static>,
    server: &str,
) -> Result<T, AppError> {
    // Negotiation is an idempotent GET and owns no mutation. Busy responses
    // can outlive a newly visible head while the previous writer cleans up.
    // Only negotiation and the explicitly read-only search POST may be replayed.
    // A search can overlap head publication and fail its final revision check.
    let retry = matches!(endpoint, Endpoint::Freshness)
        && request
            .try_clone()
            .and_then(|copy| copy.build().ok())
            .is_some_and(|copy| copy.method() == reqwest::Method::GET);
    let started = std::time::Instant::now();
    let search = matches!(endpoint, Endpoint::Search);
    let mut delay = Duration::from_secs(1);
    let mut attempts = 0;
    loop {
        let next = if retry || search {
            request.try_clone()
        } else {
            None
        };
        let mut response = request.send().await.map_err(|error| {
            if error.is_timeout() {
                timed_out(server)
            } else {
                AppError::shared(format!(
                    "could not reach the Mash service at {server}; check its address and the network"
                ))
            }
        })?;
        tracing::Span::current().record("status", response.status().as_u16());
        window::check(&response)?;
        let recognized = query_error::recognize(&mut response).await?;
        let busy = retry && response.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE;
        let changed = search && attempts == 0 && response.status() == reqwest::StatusCode::CONFLICT;
        if (busy || changed)
            && let Some(next) = next
        {
            drop(response);
            attempts += 1;
            tracing::Span::current().record("retry_attempt", attempts);
            if retry {
                crate::progress::emit(&crate::progress::Event::new(
                    crate::progress::Phase::SharedWaiting,
                    crate::progress::milliseconds(started),
                    None,
                ));
            }
            // The enclosing admission deadline bounds all attempts and releases
            // capacity on cancellation. Interactive requests use separate slots.
            tokio::time::sleep(if changed {
                Duration::from_millis(25)
            } else {
                delay
            })
            .await;
            delay = (delay * 2).min(Duration::from_secs(5));
            request = next;
            continue;
        }
        if !response.status().is_success() {
            let status = response.status();
            if status == reqwest::StatusCode::UNAUTHORIZED {
                return Err(revocation::unauthorized(response).await);
            }
            if status == reqwest::StatusCode::NOT_FOUND
                && matches!(endpoint, Endpoint::Attachment | Endpoint::Attachments)
            {
                return Err(AppError::not_found("retained attachment is unavailable"));
            }
            let query = matches!(endpoint, Endpoint::Query);
            if (search || query)
                && status == reqwest::StatusCode::BAD_REQUEST
                && let Some(error) = recognized.guidance
            {
                return Err(error);
            }
            if query {
                let message = match status.as_u16() {
                    400 => "shared query was rejected; check the target, filters and time budget",
                    404 => "shared query named a node outside this group",
                    408 | 504 => {
                        "shared query exceeded its time budget; narrow the query or choose a smaller node"
                    }
                    _ => "shared query failed; inspect `mash status`",
                };
                let mut error = AppError::shared(message);
                error.error.retryable = matches!(status.as_u16(), 408 | 504);
                return Err(error);
            }
            // Which evidence item failed and why, in the refusal's own words.
            if matches!(
                endpoint,
                Endpoint::RecordMutate | Endpoint::RecordReview | Endpoint::RecordExtract
            ) && let Some(error) = recognized.citation.or(recognized.record)
            {
                return Err(error);
            }
            // A record change names the revision it read; the service
            // refuses one the record has moved past, and trying again
            // unchanged would be refused again.
            if status == reqwest::StatusCode::CONFLICT
                && matches!(endpoint, Endpoint::RecordMutate | Endpoint::RecordReview)
            {
                return Err(crate::records::conflict(
                    "the record changed since it was read, or the operation ID was used for another request; read the record again",
                ));
            }
            // A move's confirm names its preview; a selection that changed
            // since is refused, and only a new preview can be confirmed.
            if status == reqwest::StatusCode::CONFLICT && matches!(endpoint, Endpoint::RecordMove) {
                return Err(crate::records::conflict(
                    "the records this move selects changed since its preview; preview it again",
                ));
            }
            // An annotation run starts only against its estimate, and a
            // correction only against the notes the page read; either
            // refused stays refused until they are read again.
            if status == reqwest::StatusCode::CONFLICT
                && matches!(endpoint, Endpoint::AnnotationStart)
            {
                return Err(AppError::conflict(
                    "Another run is annotating this group's chats, or the selection changed since its estimate. Estimate again before starting.",
                ));
            }
            if matches!(endpoint, Endpoint::AnnotationCorrect)
                && matches!(status.as_u16(), 400 | 409)
            {
                return Err(if status == reqwest::StatusCode::CONFLICT {
                    AppError::conflict(
                        "The notes changed since this page read them; nothing was changed. Read them again.",
                    )
                } else {
                    AppError::usage(
                        "That correction does not apply to the notes as they stand; nothing was changed.",
                    )
                });
            }
            let message = match status.as_u16() {
                409 if search => "Mash service changed while searching; retry the search",
                401 | 403 => {
                    "Mash service authorization failed; check node token and group configuration"
                }
                409 => {
                    "Mash service revision or node identity conflict; retry indexing or choose a new node_id"
                }
                400 | 413 | 422 => "Mash service rejected invalid or oversized data",
                503 if search && recognized.search_index_stale => {
                    "Search by meaning is unavailable because the search index is stale, incomplete or incompatible; inspect `mash status` for search readiness"
                }
                503 if recognized.busy => BUSY,
                503 if recognized.timed_out => STATEMENT_LIMIT,
                503 => UNAVAILABLE,
                _ => "Mash service is unavailable; retry later",
            };
            let mut error = AppError::shared(message);
            error.error.retryable = !matches!(status.as_u16(), 400 | 401 | 403 | 413 | 422);
            return Err(error);
        }
        return body::read(response, endpoint, permit).await;
    }
}
pub async fn get<T: serde::de::DeserializeOwned + Send + 'static>(
    config: &SharedConfig,
    endpoint: Endpoint,
) -> Result<T, AppError> {
    response(request(config, reqwest::Method::GET, endpoint)?, endpoint).await
}
pub async fn post<T: serde::de::DeserializeOwned + Send + 'static>(
    config: &SharedConfig,
    endpoint: Endpoint,
    body: &impl Serialize,
) -> Result<T, AppError> {
    response(
        request(config, reqwest::Method::POST, endpoint)?.json(body),
        endpoint,
    )
    .await
}

#[cfg(test)]
mod admission_tests;
