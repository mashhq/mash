// The search routes hold the library's typed async search futures.
#![recursion_limit = "256"]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Extension, Request, State, rejection::JsonRejection};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

mod admin;
mod admission;
mod analytics;
mod annotations;
mod archive;
mod assistant;
mod attachments;
mod chapters;
mod chats;
mod cli;
pub use cli::main_entry;
#[cfg(test)]
mod compatibility;
mod connection;
mod contexts;
mod coverage;
mod deployment;
mod events;
mod graph;
mod group_status;
mod ingestion;
mod insights;
mod join;
mod machines;
mod presence;
mod projects;
mod questions;
mod reads;
mod references;
mod roster;
mod routes;
mod stored_topics;
mod topics;
mod usage;
pub mod window;
#[cfg(test)]
use routes::document;
use routes::router;

use mash_history::store;
use mash_model::output::write_json;
use mash_model::{AppError, progress, redaction};
#[cfg(test)]
use mash_protocol::openapi;
use mash_protocol::shared::server::{Identity, configuration};
use mash_protocol::shared::{self, protocol};
use mash_search::{blocking, config, observability};
use mash_storage::{chat_catalog, history_query, records, storage};
use store::Store;

use mash_model::ErrorKind;

#[derive(Clone)]
struct App {
    deployment: deployment::Gate,
    activity: shared::activity::Registry,
    mutation_capacity: usize,
    store: Store,
    /// The tokens accepted now; reread while the server runs.
    nodes: roster::Nodes,
    topic_changes: Arc<tokio::sync::Notify>,
    /// The added-machines file this server follows, when it has one.
    live: Option<Arc<roster::Live>>,
    joins: Arc<tokio::sync::Semaphore>,
    connections: connection::Inbox,
    uploads: Arc<tokio::sync::Semaphore>,
    waiters: Arc<tokio::sync::Semaphore>,
    /// When each machine last checked in.
    presence: presence::Presence,
    /// This server's own Mash Insights runtime, when it has one.
    /// Explicit report root; shared with Python so paid scores stay available.
    insights_reports: Option<Arc<std::path::PathBuf>>,
    /// Admission shared by Rust chart checks and forwarded numerical work.
    insights_capacity: Arc<tokio::sync::Semaphore>,
    #[cfg(test)]
    prepare_pause: Option<Arc<insights::PreparePause>>,
    /// Where answered history reads are recorded.
    usage: usage::Recorder,
    /// The annotation service and the runs in progress.
    annotations: annotations::Annotations,
    /// The model gateway: the service, its key and requests in flight.
    assistant: assistant::Gateway,
}

#[derive(serde::Serialize)]
struct Listening {
    listening: std::net::SocketAddr,
}

struct ApiError(StatusCode, AppError);
/// A failure answers with the error body, whatever the route.
impl aide::OperationOutput for ApiError {
    type Inner = crate::AppError;
}
impl From<AppError> for ApiError {
    fn from(error: AppError) -> Self {
        let status = match error.error.kind {
            crate::ErrorKind::Usage
            | crate::ErrorKind::Configuration
            | crate::ErrorKind::QueryTimeout => StatusCode::BAD_REQUEST,
            crate::ErrorKind::Conflict => StatusCode::CONFLICT,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        };
        Self(status, error)
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}
fn json<T>(input: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    input
        .map(|Json(input)| input)
        .map_err(|error| ApiError(error.status(), AppError::usage("invalid JSON request")))
}
#[tracing::instrument(name = "http_request", skip_all, fields(request_id = crate::observability::request_id(), process_id = std::process::id(), trace_id = tracing::field::Empty, status = tracing::field::Empty, elapsed_ms = tracing::field::Empty))]
async fn authorize(State(app): State<App>, request: Request, next: Next) -> Response {
    let span = tracing::Span::current();
    if !span.is_disabled() {
        use crate::observability::http::{HEADER, TraceId};
        let mut values = request.headers().get_all(HEADER).iter();
        let id = values
            .next()
            .and_then(|value| {
                values
                    .next()
                    .is_none()
                    .then(|| TraceId::parse(value.as_bytes()))
                    .flatten()
            })
            .or_else(TraceId::generate);
        if let Some(id) = id {
            span.record("trace_id", id.as_str());
        }
    }
    let started = std::time::Instant::now();
    let proof = app.deployment.proof(&request);
    let mut response = authorize_inner(app, request, next).await;
    if response.status().is_success()
        && let Some((revision, operation)) = proof
    {
        for (header, value) in [
            ("x-mash-deployment-revision", revision),
            ("x-mash-deployment-operation", operation),
        ] {
            if let Ok(value) = axum::http::HeaderValue::from_str(&value) {
                response.headers_mut().insert(header, value);
            }
        }
    }
    tracing::Span::current().record("status", response.status().as_u16());
    tracing::Span::current().record("elapsed_ms", crate::progress::milliseconds(started));
    response
}

async fn authorize_inner(app: App, mut request: Request, next: Next) -> Response {
    if !app.deployment.admits(&mut request).await {
        return ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            AppError::shared("deployment validation is in progress"),
        )
        .into_response();
    }
    // A join string's secret is the credential of the two join routes.
    if matches!(
        request.uri().path(),
        "/v1/join" | "/v1/join/check" | "/v1/connect/request" | "/v1/connect/status"
    ) {
        return tokio::time::timeout(Duration::from_secs(30), next.run(request))
            .await
            .unwrap_or_else(|_| {
                ApiError(
                    StatusCode::REQUEST_TIMEOUT,
                    AppError::shared("request timed out"),
                )
                .into_response()
            });
    }
    // Management takes an admin key, never a machine's token.
    if request.uri().path().starts_with("/v1/admin/") {
        return admin::gate(app, request, next).await;
    }
    let token = request
        .headers()
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "));
    let roster = app.nodes.current();
    let hash = token.map(|t| blake3::hash(t.as_bytes()));
    let identity = hash.and_then(|hash| roster.tokens.get(&hash));
    let Some(identity) = identity else {
        // A credential the operator removed or replaced is told so, so the
        // machine can say why rather than report a broken token.
        if hash.is_some_and(|hash| roster.revoked.contains(&hash)) {
            let error = AppError::credential_revoked(
                "this server no longer accepts this machine's credential",
            );
            return ApiError(StatusCode::UNAUTHORIZED, error).into_response();
        }
        let mut error = AppError::shared("invalid node authorization");
        error.error.retryable = false;
        return ApiError(StatusCode::UNAUTHORIZED, error).into_response();
    };
    for (header, expected) in [
        ("x-mash-group", &identity.group_id),
        ("x-mash-node", &identity.node_id),
    ] {
        if request
            .headers()
            .get(header)
            .is_some_and(|value| value.to_str().ok() != Some(expected.as_str()))
        {
            let mut error = AppError::shared("token does not match configured node identity");
            error.error.retryable = false;
            return ApiError(StatusCode::FORBIDDEN, error).into_response();
        }
    }
    request.extensions_mut().insert(identity.clone());
    let timeout = if matches!(
        request.uri().path(),
        "/v1/ingestion" | "/v1/ingestion/batch" | "/v1/archive" | "/v1/archive/import"
    ) {
        Duration::from_mins(30)
    } else if request.uri().path().starts_with("/v1/assistant/") {
        // A reflection's longest reply, and room to pass it on.
        Duration::from_mins(22)
    } else {
        Duration::from_secs(600)
    };
    tokio::time::timeout(timeout, next.run(request))
        .await
        .unwrap_or_else(|_| {
            ApiError(
                StatusCode::REQUEST_TIMEOUT,
                AppError::shared("request timed out"),
            )
            .into_response()
        })
}
async fn fingerprints(
    State(app): State<App>,
    Extension(id): Extension<Identity>,
) -> Result<Json<shared::FingerprintReport>, ApiError> {
    Ok(Json(
        app.store
            .fingerprint_report(&id.group_id, id.dimensions)
            .await?,
    ))
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct SharedQuery {
    /// Member of the caller's group; defaults to the caller's own node.
    #[serde(default)]
    node: Option<String>,
    request: crate::history_query::Request,
}

/// Typed, read-only query over one machine's history. Scope is derived from
/// the token, never the body: `node` may only name a member of that group, and
/// there is no SQL field to accept.
async fn query(
    State(app): State<App>,
    Extension(id): Extension<Identity>,
    input: Result<Json<SharedQuery>, JsonRejection>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let SharedQuery { node, request } = json(input)?;
    let target = match node {
        None => id,
        Some(node) => app
            .nodes
            .current()
            .tokens
            .values()
            .find(|candidate| candidate.group_id == id.group_id && candidate.node_id == node)
            .cloned()
            .ok_or_else(|| {
                ApiError(
                    StatusCode::NOT_FOUND,
                    AppError::usage("node is not in this group"),
                )
            })?,
    };
    Ok(Json(
        app.store
            .query(&target, request, Duration::from_secs(30))
            .await?,
    ))
}

async fn freshness(
    State(app): State<App>,
    Extension(id): Extension<Identity>,
    client: Option<Extension<window::Client>>,
) -> Result<Json<window::Named<shared::Freshness>>, ApiError> {
    let mut freshness = app.store.freshness(&id).await?;
    freshness.activity = Some(app.activity.snapshot(
        &id.group_id,
        app.mutation_capacity,
        app.uploads.available_permits(),
    ));
    freshness.unpublished_nodes = Some(unpublished_nodes(
        &app.nodes.current().tokens,
        &id.group_id,
        &freshness,
    ));
    window::fit_freshness(client.as_deref(), &mut freshness);
    Ok(Json(window::Named::new(client.as_deref(), freshness)))
}

fn unpublished_nodes(
    identities: &HashMap<blake3::Hash, Identity>,
    group: &str,
    freshness: &shared::Freshness,
) -> Vec<String> {
    identities
        .values()
        .filter(|id| {
            id.group_id == group
                && !freshness
                    .nodes
                    .iter()
                    .any(|node| node.node_id == id.node_id)
        })
        .map(|id| id.node_id.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}
mod memory;
mod mutations;
mod search;

pub use machines::{add_admin, add_node, retire, revoke_admin};
mod diagnostics;
pub use diagnostics::{preflight_database, rehearse_database, top_statements};

mod serve;
pub use serve::{Activation, run};

#[cfg(feature = "test-support")]
pub mod test_support;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod contract {
    #[test]
    fn analytics_builder_contract_preserves_distinct_query_requests() {
        let document = super::document();
        let request = |path: &str| {
            document["paths"][path]["post"]["requestBody"]["content"]["application/json"]["schema"]
                ["$ref"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let legacy = request("/v1/query");
        let sql = request("/v1/analytics/query");
        let builder = request("/v1/analytics/builder/query");
        assert_ne!(legacy, builder);
        assert_ne!(sql, builder);
        assert_eq!(builder, request("/v1/analytics/builder/inspect"));
        let schema = |reference: &str| {
            document
                .pointer(reference.strip_prefix('#').unwrap())
                .unwrap()
        };
        let legacy_request = schema(&legacy)["properties"]["request"]["$ref"]
            .as_str()
            .unwrap();
        assert!(schema(legacy_request)["properties"].get("target").is_some());
        assert!(schema(&sql)["properties"].get("sql").is_some());
        assert!(schema(&builder)["properties"].get("measures").is_some());
        assert!(schema(&builder)["properties"].get("sql").is_none());
    }

    /// `docs/internal/shared-server-openapi.json` is a reference copy of this
    /// server's API. Rewrite it with `MASH_WRITE_CONTRACT=1` after changing a
    /// route or a type it reads or answers with.
    #[test]
    fn committed_server_contract_matches_the_routes() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/internal/shared-server-openapi.json");
        let mut current = serde_json::to_string_pretty(&super::document()).unwrap();
        current.push('\n');
        if std::env::var_os("MASH_WRITE_CONTRACT").is_some() {
            std::fs::write(&path, &current).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            committed == current,
            "docs/internal/shared-server-openapi.json is out of date: rerun this test with MASH_WRITE_CONTRACT=1"
        );
    }
}
