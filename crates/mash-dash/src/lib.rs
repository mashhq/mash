//! `mash dash`: read-only history with optional authenticated service control.
//! It serves the front end built from `dashboard/` (embedded at compile time)
//! and a small JSON API over the same typed core as the CLI and MCP. It binds
//! to loopback by default and answers only requests addressed to the bound
//! host, so other sites cannot reach it by DNS rebinding; it sends no CORS headers.
// The search futures this crate drives nest deeper than the default limit
// when the compiler proves them `Send`, as they do in `mash-app`.
#![recursion_limit = "256"]

use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use mash_app::core::{self, Operation, Paths, Request};
use mash_app::{
    build_revision, chat_catalog, config, observability, openapi, projects, records, runtime,
    search_filter, search_results, shared, storage, views, watch, write_json,
};
use mash_mcp as mcp;
use mash_model::{AppError, ErrorBody, ErrorKind, progress, provider, redaction};
use std::net::SocketAddr;
use std::sync::Arc;

mod access;
mod annotations;
pub(crate) use access::allowed_hosts;
mod assets;
mod assistant;
mod attachment;
mod contract;
mod graph;
mod hardening;
mod history;
mod insights;
mod live;
mod open_in;
mod project_changes;
mod project_choices;
mod references;
mod review;
mod search;
mod server;
mod services;
mod settings;
mod setup;
mod startup;
mod usage;

pub use assets::has_web_dashboard;
pub use startup::run;

struct Dash {
    paths: Paths,
    hosts: Vec<String>,
    /// Whether only this machine can reach the dashboard.
    loopback: bool,
    access: access::Access,
    /// Bounds model work across dashboard requests.
    model_work: std::sync::Arc<tokio::sync::Semaphore>,
    services: services::Services,
    console: crate::mcp::console::Console,
    live: live::Live,
    /// Questions the assistant may be answering at once.
    questions: Arc<tokio::sync::Semaphore>,
    /// Months Mashy is writing, one at a time each.
    reflections: insights::Writings,
}

/// How other devices reach this dashboard.
pub struct Reach {
    pub listen: SocketAddr,
    /// Names a reverse proxy or private network gives the dashboard.
    pub hosts: Vec<String>,
    /// Environment variable holding the token every visitor signs in with.
    pub access_token_env: Option<String>,
}

/// Every API route with its description, and the contract document they add
/// up to (see `contract`).
fn api() -> (Router<Arc<Dash>>, aide::openapi::OpenApi) {
    let mut document = aide::openapi::OpenApi {
        info: aide::openapi::Info {
            title: "mash dash".into(),
            description: Some(
                "The local dashboard's API. Generated from the server's routes; do not edit."
                    .into(),
            ),
            version: "1".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let router = annotations::routes(project_changes::routes(insights::routes(
        project_choices::routes(settings::routes(review::routes(history::routes(
            setup::routes(assistant::routes(live::routes(services::routes(
                server::routes(aide::axum::ApiRouter::new()),
            )))),
        )))),
    )))
    .finish_api(&mut document);
    (router, document)
}

/// The routes that read history and status.
/// The contract every route above keeps, as an `OpenAPI` document.
async fn openapi() -> Response {
    static DOCUMENT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();
    axum::Json(DOCUMENT.get_or_init(|| contract::document(&api().1))).into_response()
}

fn router(state: Arc<Dash>) -> Router {
    api()
        .0
        .route("/api/openapi.json", axum::routing::get(openapi))
        .route("/api/session", axum::routing::get(session).post(sign_in))
        .route("/api/session/end", axum::routing::post(sign_out))
        .route("/api/session/code", axum::routing::post(sign_in_code))
        .fallback(axum::routing::get(asset))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            usage::record,
        ))
        .layer(axum::middleware::from_fn_with_state(state.clone(), guard))
        // The chat catalogue is over a megabyte of JSON for a few thousand
        // chats; a phone on a slow link should not have to carry all of it.
        .layer(
            tower_http::compression::CompressionLayer::new()
                .quality(tower_http::CompressionLevel::Fastest),
        )
        .layer(axum::middleware::from_fn(trace))
        .with_state(state)
}

/// One span per request when tracing is on (`MASH_TRACE=1`). It opens when
/// the request arrives and closes when the response is ready or the browser
/// goes away, so a span that closes without a status is a request the client
/// abandoned. Only the path is recorded: queries can hold search text.
#[tracing::instrument(name = "http_request", skip_all, fields(request_id = crate::observability::request_id(), process_id = std::process::id(), method = %request.method(), path = request.uri().path(), status = tracing::field::Empty, elapsed_ms = tracing::field::Empty))]
async fn trace(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let started = std::time::Instant::now();
    let response = next.run(request).await;
    let span = tracing::Span::current();
    span.record("status", response.status().as_u16());
    span.record("elapsed_ms", crate::progress::milliseconds(started));
    response
}

async fn guard(
    State(state): State<Arc<Dash>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !state
        .hosts
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(host))
    {
        return (StatusCode::MISDIRECTED_REQUEST, "unexpected Host header").into_response();
    }
    let path = request.uri().path();
    let service_path = path == "/api/services" || path.starts_with("/api/services/");
    let session_path = matches!(path, "/api/session" | "/api/session/end");
    // The page and its assets say nothing about history; everything under
    // /api does, except the build stamp and signing in. Local service routes
    // also accept their explicitly configured bearer token.
    let service_token =
        service_path && state.services.has_token() && state.services.authorized(request.headers());
    if path.starts_with("/api/")
        && path != "/api/health"
        && !session_path
        && !service_token
        && !state.access.signed_in(request.headers())
    {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(AppError::configuration(
                "Sign in with the dashboard access token",
            )),
        )
            .into_response();
    }
    if service_path
        && request.uri().path() != "/api/services/access"
        && !state.services.authorized(request.headers())
    {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(AppError::configuration(
                "Unlock services with the dashboard access token",
            )),
        )
            .into_response();
    }
    let service_action =
        (session_path || path == "/api/session/code" || access::takes_post(request.uri().path()))
            && request.method() == axum::http::Method::POST;
    if service_action && let Some(origin) = request.headers().get(header::ORIGIN) {
        let valid = origin
            .to_str()
            .ok()
            .and_then(|value| reqwest::Url::parse(value).ok())
            .is_some_and(|url| {
                matches!(url.scheme(), "http" | "https")
                    && url.authority().eq_ignore_ascii_case(host)
            });
        if !valid {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    if !service_action
        && request.method() != axum::http::Method::GET
        && request.method() != axum::http::Method::HEAD
    {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let cache = hardening::Cache::of(request.uri().path());
    hardening::harden(next.run(request).await, cache)
}

/// Whether this dashboard asks visitors to sign in, and whether this one has.
async fn session(State(state): State<Arc<Dash>>, headers: axum::http::HeaderMap) -> Response {
    axum::Json(serde_json::json!({
        "required": state.access.required(),
        "signed_in": state.access.signed_in(&headers),
    }))
    .into_response()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SignIn {
    token: String,
}

/// A reverse proxy that ends TLS says so; the cookie is then kept to HTTPS.
fn forwarded_https(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("https"))
}

async fn sign_in(
    State(state): State<Arc<Dash>>,
    headers: axum::http::HeaderMap,
    input: Result<axum::Json<SignIn>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Ok(axum::Json(input)) = input else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match state
        .access
        .sign_in(&input.token, forwarded_https(&headers))
    {
        Ok(cookie) => (
            [(header::SET_COOKIE, cookie)],
            axum::Json(serde_json::json!({ "required": true, "signed_in": true })),
        )
            .into_response(),
        Err(access::Refusal::Wrong) => (
            StatusCode::UNAUTHORIZED,
            axum::Json(AppError::configuration("That access token is not right")),
        )
            .into_response(),
        Err(access::Refusal::TooMany) => (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(AppError::configuration(
                "Too many wrong tokens; wait a minute and try again",
            )),
        )
            .into_response(),
    }
}

/// A short code for signing one more browser in; the guard has already
/// required the caller to be signed in.
async fn sign_in_code(State(state): State<Arc<Dash>>) -> Response {
    if !state.access.required() {
        return (
            StatusCode::CONFLICT,
            axum::Json(AppError::configuration(
                "this dashboard has no access token, so there is nothing to sign in to",
            )),
        )
            .into_response();
    }
    match state.access.issue_code() {
        Ok(code) => axum::Json(serde_json::json!({ "code": code, "minutes": 10 })).into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(error)).into_response(),
    }
}

async fn sign_out(State(state): State<Arc<Dash>>, headers: axum::http::HeaderMap) -> Response {
    (
        [(
            header::SET_COOKIE,
            access::Access::sign_out(forwarded_https(&headers)),
        )],
        axum::Json(serde_json::json!({
            "required": state.access.required(),
            "signed_in": !state.access.required(),
        })),
    )
        .into_response()
}

use usage::json_result;

async fn asset(uri: Uri) -> Response {
    if uri.path().starts_with("/api/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let path = match uri.path() {
        "/" => "/index.html",
        other => other,
    };
    let Some((_, body)) = assets::ASSETS.iter().find(|(route, _)| *route == path) else {
        if !has_web_dashboard() {
            return (
                [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                "<!doctype html><title>Mash</title><h1>The dashboard has not been built into this copy of Mash</h1><p>Use <a href=\"https://getmash.io/search/#your-first-search\">terminal search</a> or <a href=\"https://getmash.io/install-methods/#include-the-web-dashboard\">build with the dashboard</a>.</p>",
            )
                .into_response();
        }
        return StatusCode::NOT_FOUND.into_response();
    };
    ([(header::CONTENT_TYPE, content_type(path))], *body).into_response()
}

mod static_files;
use static_files::content_type;

#[cfg(test)]
mod tests;
