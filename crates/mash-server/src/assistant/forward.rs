//! `POST /v1/assistant/{dialect}/chat/completions`: one request checked,
//! held against the group's limits, sent once to the model service with the
//! service's key, and its reply passed back as it came, a stream as a
//! stream. An answer of the model service's other than success is passed on
//! with its status, so a client reads a refused key, missing credit or a
//! limit as it would from the service itself.
use super::request::Completion;
use super::spend::{Ledger, estimate};
use super::{Gateway, Route, Service, dialect, unanswered};
use crate::{ApiError, App, AppError, Identity};
use axum::body::{Body, Bytes};
use axum::extract::{Extension, Path, Request, State};
use axum::http::{StatusCode, header::CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use mash_llm::{Reported, reported};
use std::time::Duration;
use tokio::sync::OwnedSemaphorePermit;

/// Bytes of a request body.
pub(super) const MAX_REQUEST: usize = 2 * 1024 * 1024;
/// Bytes of a whole reply, and of a model service's refusal.
const MAX_REPLY: usize = 2 * 1024 * 1024;
const MAX_REFUSAL: usize = 64 * 1024;
/// Bytes of a streamed reply.
const MAX_STREAM: usize = 4 * 1024 * 1024;
/// Bytes of one streamed line that is read for the reply's usage.
const MAX_FRAME: usize = 256 * 1024;

/// How long a reply may take: five minutes for 24,000 reply tokens, scaled,
/// at least 90 seconds and at most 21 minutes.
pub(super) fn deadline(reply_tokens: u32) -> Duration {
    Duration::from_secs(
        (u64::from(reply_tokens) * 300)
            .div_ceil(24_000)
            .clamp(90, 1_260),
    )
}

/// A response's content type, as it is passed on.
pub(super) fn content_type(response: &reqwest::Response) -> String {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("application/json")
        .to_owned()
}

/// A response's whole body, when it is no larger than `limit`.
pub(super) async fn bounded(mut response: reqwest::Response, limit: usize) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > limit {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}

/// The `usage` a streamed reply reports, read line by line from its
/// `data:` frames; the last one that reports tokens is the reply's.
#[derive(Default)]
pub(super) struct Frames {
    partial: Vec<u8>,
    pub(super) usage: Option<Reported>,
}

impl Frames {
    pub(super) fn push(&mut self, chunk: &[u8]) {
        for byte in chunk {
            if *byte == b'\n' {
                let line = std::mem::take(&mut self.partial);
                self.line(&line);
            } else if self.partial.len() < MAX_FRAME {
                self.partial.push(*byte);
            }
        }
    }

    fn line(&mut self, line: &[u8]) {
        let Some(data) = line.strip_prefix(b"data:") else {
            return;
        };
        if let Some(found) = reported(data.trim_ascii())
            .filter(|found| found.input_tokens.is_some() || found.output_tokens.is_some())
        {
            self.usage = Some(found);
        }
    }
}

/// Forward one chat-completions request for the caller's group.
pub(crate) async fn completions(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Path(route): Path<Route>,
    request: Request,
) -> Result<Response, ApiError> {
    let gateway = app.assistant.clone();
    let service = gateway.service(&identity.group_id)?;
    dialect(&service, &route)?;
    let permit = admit(&gateway)?;
    let body = tokio::time::timeout(
        Duration::from_mins(1),
        axum::body::to_bytes(request.into_body(), MAX_REQUEST),
    )
    .await
    .map_err(|_| AppError::usage("the assistant request was not received in time"))?
    .map_err(|_| AppError::usage("the assistant request exceeds 2 MiB or could not be read"))?;
    send_checked(app, identity, service, permit, &body, true, None).await
}

/// Send a service-owned non-streaming request through the checked gateway.
pub(crate) async fn buffered(
    app: App,
    identity: Identity,
    service: Service,
    body: &[u8],
) -> Result<axum::http::Response<Bytes>, ApiError> {
    let permit = admit(&app.assistant)?;
    let (parts, body) = send_checked(app, identity, service, permit, body, false, None)
        .await?
        .into_parts();
    let body = axum::body::to_bytes(body, MAX_REPLY)
        .await
        .map_err(|_| unanswered())?;
    Ok(axum::http::Response::from_parts(parts, body))
}

pub(super) fn admit(gateway: &Gateway) -> Result<OwnedSemaphorePermit, ApiError> {
    gateway.in_flight.clone().try_acquire_owned().map_err(|_| {
        ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            AppError::usage(
                "The assistant is answering as many requests as it takes at once. Nothing was sent; try again when one finishes.",
            ),
        )
    })
}

pub(super) async fn send_checked(
    app: App,
    identity: Identity,
    service: Service,
    permit: OwnedSemaphorePermit,
    body: &[u8],
    streaming_allowed: bool,
    session_id: Option<&str>,
) -> Result<Response, ApiError> {
    if body.len() > MAX_REQUEST {
        return Err(AppError::usage("the assistant request exceeds 2 MiB").into());
    }
    let mut completion = Completion::checked(body, &service.config)?;
    completion.session_id = session_id.map(str::to_owned);
    let streams = completion.streams();
    if streams && !streaming_allowed {
        return Err(AppError::usage("This assistant request uses a buffered reply.").into());
    }
    let tokens = estimate(body.len(), completion.reply_tokens());
    let spent = app
        .store
        .history()
        .model_spend(&identity.group_id)
        .await?
        .totals;
    let pricing = match service.limits.monthly_cost_limit_usd {
        Some(_) => {
            mash_llm::pricing::cached(&service.config.base_url, &service.token, &completion.model)
                .await
        }
        None => None,
    };
    let hold = app
        .assistant
        .reserve(&identity.group_id, &service, spent, pricing, tokens)
        .map_err(|error| ApiError(StatusCode::TOO_MANY_REQUESTS, error))?;
    let timeout = deadline(completion.reply_tokens());
    let forwarded = serde_json::to_vec(&completion)
        .map_err(|_| AppError::internal("encode the assistant request"))?;
    let ledger = Ledger {
        input: mash_llm::spend::input_tokens(mash_llm::spend::count(body.len())),
        model: completion.model,
        app,
        identity,
        service,
        hold,
        permit,
    };
    send(ledger, forwarded, timeout, streams).await
}

async fn send(
    ledger: Ledger,
    body: Vec<u8>,
    timeout: Duration,
    streams: bool,
) -> Result<Response, ApiError> {
    let client = mash_llm::CLIENT
        .as_ref()
        .map_err(|_| AppError::internal("the model client is unavailable"))?;
    let config = &ledger.service.config;
    let url = format!("{}/chat/completions", config.base_url.trim_end_matches('/'));
    let sent = body.len();
    let response = client
        .post(url)
        .bearer_auth(&*ledger.service.token)
        .header(CONTENT_TYPE, "application/json")
        .timeout(timeout)
        .body(body)
        .send()
        .await;
    let Ok(response) = response else {
        tracing::info!(group = %ledger.identity.group_id, bytes = sent, "assistant request unanswered");
        return Err(unanswered());
    };
    let status = response.status();
    let kind = content_type(&response);
    tracing::info!(group = %ledger.identity.group_id, bytes = sent, status = status.as_u16(), streams, "assistant request forwarded");
    if !status.is_success() {
        // Nothing is recorded for a refusal; the hold goes with the ledger.
        let refusal = bounded(response, MAX_REFUSAL).await.unwrap_or_default();
        return Ok((status, [(CONTENT_TYPE, kind)], refusal).into_response());
    }
    if !streams {
        let Some(reply) = bounded(response, MAX_REPLY).await else {
            ledger.record(None).await;
            return Err(unanswered());
        };
        ledger.record(reported(&reply)).await;
        return Ok((status, [(CONTENT_TYPE, kind)], reply).into_response());
    }
    let stream = relay(response, ledger);
    Ok((status, [(CONTENT_TYPE, kind)], Body::from_stream(stream)).into_response())
}

/// What a stream's relay carries: the upstream's chunks, what they reported
/// and, until the stream ends, the request's ledger. Dropped before the end
/// (the caller went away), the ledger is recorded from what arrived.
struct Relay {
    upstream: futures_util::stream::BoxStream<'static, reqwest::Result<Bytes>>,
    frames: Frames,
    ledger: Option<Ledger>,
    size: usize,
}

impl Drop for Relay {
    fn drop(&mut self) {
        if let Some(ledger) = self.ledger.take() {
            tokio::spawn(ledger.record(self.frames.usage));
        }
    }
}

fn relay(
    response: reqwest::Response,
    ledger: Ledger,
) -> impl futures_util::Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static {
    let relay = Relay {
        upstream: response.bytes_stream().boxed(),
        frames: Frames::default(),
        ledger: Some(ledger),
        size: 0,
    };
    futures_util::stream::unfold(relay, |mut relay| async move {
        let failed = |message: &str| Some(Err(std::io::Error::other(message.to_owned())));
        let item = match relay.upstream.next().await {
            Some(Ok(chunk)) if relay.size + chunk.len() <= MAX_STREAM => {
                relay.size += chunk.len();
                relay.frames.push(&chunk);
                Some(Ok(chunk))
            }
            Some(Ok(_)) => failed("the assistant's reply exceeded its size limit"),
            Some(Err(_)) => failed("the assistant's reply was interrupted"),
            None => {
                if let Some(ledger) = relay.ledger.take() {
                    ledger.record(relay.frames.usage).await;
                }
                None
            }
        };
        let ended = matches!(item, Some(Err(_)));
        item.map(|item| {
            if ended && let Some(ledger) = relay.ledger.take() {
                tokio::spawn(ledger.record(relay.frames.usage));
                relay.upstream = futures_util::stream::empty().boxed();
            }
            (item, relay)
        })
    })
}
