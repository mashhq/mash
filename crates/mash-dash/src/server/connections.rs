//! Browser-facing connection requests. The remote administrator approves the
//! request; the dashboard then applies it through the same setup core as init.
use super::{Dash, apply, failed, management, may_change, refused, server_error};
use aide::axum::ApiRouter;
use aide::axum::routing::{get_with, post_with};
use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use mash_app::shared::connection::{Approval, Pending, Receipt, Start, Status};
use mash_app::shared::join::{Credential, Join};
use mash_app::shared::manage;
use mash_app::shared::server::{enrollment, report::Done};
use mash_model::AppError;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const LOCAL_REQUESTS_LIMIT: usize = 16;
const LOCAL_REQUEST_LIFETIME: Duration = Duration::from_secs(10 * 60);
static REQUESTS: Mutex<Vec<LocalRequest>> = Mutex::new(Vec::new());

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use crate::contract::{changes, reads};
    router
        .api_route(
            "/api/server/connection/request",
            post_with(
                request,
                changes::<Connection>(
                    "/api/server/connection/request",
                    "Ask a Mash server to connect this machine.",
                ),
            ),
        )
        .api_route(
            "/api/server/connection/status",
            post_with(
                status,
                changes::<ConnectionState>(
                    "/api/server/connection/status",
                    "Save an approved machine connection.",
                ),
            ),
        )
        .api_route(
            "/api/server/admin/connections",
            get_with(
                pending,
                reads::<Vec<Pending>>(
                    "/api/server/admin/connections",
                    "List pending machine connection requests.",
                ),
            ),
        )
        .api_route(
            "/api/server/admin/connections/approve",
            post_with(
                approve,
                changes::<Done>(
                    "/api/server/admin/connections/approve",
                    "Approve one machine's connection request.",
                ),
            ),
        )
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ConnectionInput {
    address: String,
    node_id: String,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ConnectionReceipt {
    request_id: String,
}

#[derive(Clone)]
struct ConnectionProof {
    address: String,
    node_id: String,
    secret: String,
    token: String,
    revision: String,
}

// Only the browser's opaque request ID leaves the dashboard. The credential
// and the server's receipt are held here until installation or expiry.
struct LocalRequest {
    id: String,
    config_path: PathBuf,
    expires: Instant,
    proof: Option<ConnectionProof>,
}

#[derive(Serialize, schemars::JsonSchema)]
#[schemars(rename = "MachineConnectionRequest")]
struct Connection {
    pending: Pending,
    request_id: String,
}

#[derive(Clone, Copy, Serialize, schemars::JsonSchema)]
#[schemars(rename = "MachineConnectionState")]
#[serde(rename_all = "kebab-case")]
enum ConnectionState {
    Pending,
    Connected,
    Expired,
}

pub(super) fn revision(text: Option<&str>) -> String {
    text.map_or_else(String::new, |text| {
        blake3::hash(text.as_bytes()).to_hex().to_string()
    })
}

async fn current_revision(state: &Dash) -> Result<String, AppError> {
    let paths = state.paths.clone();
    tokio::task::spawn_blocking(move || {
        let path = crate::settings::configuration_path(&paths)?;
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(revision(Some(&text))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(revision(None)),
            Err(error) => Err(AppError::io(error)),
        }
    })
    .await
    .map_err(|_| AppError::internal("read machine settings"))?
}

fn invalid() -> Response {
    failed(
        StatusCode::BAD_REQUEST,
        &AppError::usage("invalid machine connection request"),
    )
}

async fn request(
    State(state): State<Arc<Dash>>,
    input: Result<Json<ConnectionInput>, JsonRejection>,
) -> Response {
    if !may_change(&state) {
        return refused();
    }
    let Ok(Json(ConnectionInput { address, node_id })) = input else {
        return invalid();
    };
    match start(&state, &address, node_id).await {
        Ok(connection) => ([(header::CACHE_CONTROL, "no-store")], Json(connection)).into_response(),
        Err(error) => server_error(&error),
    }
}

async fn start(state: &Dash, address: &str, node_id: String) -> Result<Connection, AppError> {
    let address = manage::connection_address(address)?;
    let node_id = node_id.trim().to_owned();
    mash_app::config::validate_identifier(&node_id, "machine name")?;
    let revision = current_revision(state).await?;
    let config_path = crate::settings::configuration_path(&state.paths)?;
    let request_id = enrollment::secret()?;
    let secret = enrollment::secret()?;
    let token = enrollment::secret()?;
    let pending = manage::request_connection(
        &address,
        &Start {
            node_id: node_id.clone(),
            secret: secret.clone(),
        },
    )
    .await?;
    let mut requests = REQUESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = Instant::now();
    requests.retain(|entry| entry.expires > now);
    if requests.len() >= LOCAL_REQUESTS_LIMIT {
        return Err(AppError::conflict(
            "too many open connection requests on this computer",
        ));
    }
    requests.push(LocalRequest {
        id: request_id.clone(),
        config_path,
        expires: now + LOCAL_REQUEST_LIFETIME,
        proof: Some(ConnectionProof {
            address,
            node_id,
            secret,
            token,
            revision,
        }),
    });
    Ok(Connection {
        pending,
        request_id,
    })
}

async fn status(
    State(state): State<Arc<Dash>>,
    input: Result<Json<ConnectionReceipt>, JsonRejection>,
) -> Response {
    if !may_change(&state) {
        return refused();
    }
    let Ok(Json(receipt)) = input else {
        return invalid();
    };
    match poll(&state, &receipt.request_id).await {
        Ok(state) => Json(state).into_response(),
        Err(error) => server_error(&error),
    }
}

async fn poll(state: &Dash, id: &str) -> Result<ConnectionState, AppError> {
    let config_path = crate::settings::configuration_path(&state.paths)?;
    let proof = {
        let mut requests = REQUESTS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = Instant::now();
        requests.retain(|entry| entry.expires > now);
        let Some(entry) = requests
            .iter()
            .find(|entry| entry.id == id && entry.config_path == config_path)
        else {
            return Ok(ConnectionState::Expired);
        };
        let Some(proof) = &entry.proof else {
            return Ok(ConnectionState::Connected);
        };
        proof.clone()
    };
    let outcome = finish(state, proof).await?;
    let mut requests = REQUESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match outcome {
        ConnectionState::Connected => {
            if let Some(entry) = requests.iter_mut().find(|entry| entry.id == id) {
                entry.proof = None;
            }
        }
        ConnectionState::Expired => requests.retain(|entry| entry.id != id),
        ConnectionState::Pending => (),
    }
    Ok(outcome)
}

async fn finish(state: &Dash, proof: ConnectionProof) -> Result<ConnectionState, AppError> {
    let address = proof.address;
    let answer = manage::connection_status(
        &address,
        &Receipt {
            secret: proof.secret.clone(),
        },
    )
    .await?;
    match answer {
        Status::Pending => Ok(ConnectionState::Pending),
        Status::Expired => Ok(ConnectionState::Expired),
        Status::Approved { group_id, node_id } => {
            if node_id != proof.node_id {
                return Err(AppError::conflict(
                    "the server approved a different machine name",
                ));
            }
            mash_app::config::validate_identifier(&group_id, "group_id")?;
            mash_app::config::validate_identifier(&node_id, "node_id")?;
            let join = Join {
                api_url: address,
                group_id,
                node_id,
                credential: Credential::Approval {
                    secret: proof.secret,
                    token: proof.token,
                },
            };
            apply(state, join, proof.revision).await?;
            Ok(ConnectionState::Connected)
        }
    }
}

async fn pending(State(state): State<Arc<Dash>>) -> Response {
    let (config, key) = match management(&state).await {
        Ok(found) => found,
        Err(response) => return *response,
    };
    match manage::connections(&config, &key).await {
        Ok(requests) => Json(requests).into_response(),
        Err(error) => server_error(&error),
    }
}

async fn approve(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Approval>, JsonRejection>,
) -> Response {
    let (config, key) = match management(&state).await {
        Ok(found) => found,
        Err(response) => return *response,
    };
    let Ok(Json(approval)) = input else {
        return invalid();
    };
    match manage::approve_connection(&config, &key, &approval).await {
        Ok(done) => Json(done).into_response(),
        Err(error) => server_error(&error),
    }
}
