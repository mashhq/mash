//! A bounded inbox of machine connection requests, with grants saved using the
//! existing enrollment store only after a server administrator approves.
use std::collections::BTreeMap;
use std::sync::Arc;

use aide::axum::ApiRouter;
use aide::axum::routing::{get, post_with};
use aide::transform::TransformOperation;
use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Extension, State};
use axum::http::StatusCode;
use mash_model::AppError;
use mash_protocol::shared::connection::{Approval, Pending, Receipt, Start, Status};
use mash_protocol::shared::server::report::Done;
use mash_protocol::shared::server::{configuration, enrollment};

use super::{ApiError, App, admin, join, json};

const LIFETIME_SECONDS: u64 = 10 * 60;
const MAX_PENDING: usize = 64;

struct Request {
    view: Pending,
    hash: blake3::Hash,
}

#[derive(Clone, Default)]
pub(crate) struct Inbox(Arc<tokio::sync::Mutex<BTreeMap<String, Request>>>);

pub(crate) fn routes() -> ApiRouter<App> {
    ApiRouter::new()
        .api_route("/v1/connect/request", post_with(start, json_input::<Start>))
        .api_route(
            "/v1/connect/status",
            post_with(status, json_input::<Receipt>),
        )
        .api_route("/v1/admin/connections", get(pending))
        .api_route(
            "/v1/admin/connections/approve",
            post_with(approve, json_input::<Approval>),
        )
}

fn json_input<T: schemars::JsonSchema>(
    operation: TransformOperation<'_>,
) -> TransformOperation<'_> {
    operation.input::<Json<T>>()
}

fn not_offered() -> ApiError {
    ApiError(
        StatusCode::NOT_FOUND,
        AppError::usage("this server does not accept connection requests"),
    )
}

fn expired() -> ApiError {
    ApiError(
        StatusCode::GONE,
        AppError::usage("this connection request expired"),
    )
}

async fn start(
    State(app): State<App>,
    input: Result<Json<Start>, JsonRejection>,
) -> Result<Json<Pending>, ApiError> {
    let Start { node_id, secret } = json(input)?;
    app.live.as_ref().ok_or_else(not_offered)?;
    if app.nodes.current().admins.is_empty() {
        return Err(AppError::configuration(
            "this server does not have an admin key yet; ask its operator to set one up",
        )
        .into());
    }
    let _permit = join::admitted(&app)?;
    join::valid_secret(&secret)?;
    mash_search::config::validate_identifier(&node_id, "machine name")?;
    let hash = blake3::hash(secret.as_bytes());
    let code = hash.to_hex()[..12].to_owned();
    let now = enrollment::now();
    let mut inbox = app.connections.0.lock().await;
    inbox.retain(|_, entry| entry.view.expires_at > now);
    if let Some(entry) = inbox.get(&code) {
        if entry.hash == hash && entry.view.node_id == node_id {
            return Ok(Json(entry.view.clone()));
        }
        return Err(AppError::conflict("start a new connection request").into());
    }
    if inbox.len() >= MAX_PENDING {
        return Err(ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            AppError::shared("this server has too many pending connections; try again later"),
        ));
    }
    let view = Pending {
        code: code.clone(),
        node_id,
        expires_at: now + LIFETIME_SECONDS,
    };
    inbox.insert(
        code,
        Request {
            view: view.clone(),
            hash,
        },
    );
    Ok(Json(view))
}

async fn status(
    State(app): State<App>,
    input: Result<Json<Receipt>, JsonRejection>,
) -> Result<Json<Status>, ApiError> {
    let Receipt { secret } = json(input)?;
    join::valid_secret(&secret)?;
    let live = app.live.as_ref().ok_or_else(not_offered)?;
    let _permit = join::admitted(&app)?;
    let hash = blake3::hash(secret.as_bytes());
    let code = hash.to_hex()[..12].to_owned();
    let now = enrollment::now();
    if app
        .connections
        .0
        .lock()
        .await
        .get(&code)
        .is_some_and(|entry| entry.hash == hash && entry.view.expires_at > now)
    {
        return Ok(Json(Status::Pending));
    }
    let path = live.configuration.clone();
    let answer = mash_search::blocking(move || {
        let added = enrollment::read(&path)?;
        Ok(match enrollment::check(&added, &secret, now) {
            (enrollment::JoinStatus::Ready | enrollment::JoinStatus::Used, Some(entry)) => {
                Status::Approved {
                    group_id: entry.group_id.clone(),
                    node_id: entry.node_id.clone(),
                }
            }
            _ => Status::Expired,
        })
    })
    .await?;
    Ok(Json(answer))
}

async fn pending(
    State(app): State<App>,
    Extension(_admin): Extension<admin::Admin>,
) -> Json<Vec<Pending>> {
    let now = enrollment::now();
    let inbox = app.connections.0.lock().await;
    Json(
        inbox
            .values()
            .filter(|entry| entry.view.expires_at > now)
            .map(|entry| entry.view.clone())
            .collect(),
    )
}

async fn approve(
    State(app): State<App>,
    Extension(operator): Extension<admin::Admin>,
    input: Result<Json<Approval>, JsonRejection>,
) -> Result<Json<Done>, ApiError> {
    let Approval {
        code,
        group_id,
        replace,
    } = json(input)?;
    if !app.store.serves(&group_id) {
        return Err(AppError::usage("choose a group served by this Mash server").into());
    }
    let live = app.live.as_ref().ok_or_else(not_offered)?;
    let config = configuration::load(&live.configuration).await?;
    let configured = configuration::configured(&config);
    let mut inbox = app.connections.0.lock().await;
    let entry = inbox.get(&code).ok_or_else(expired)?;
    let node_id = entry.view.node_id.clone();
    let expires_at = entry.view.expires_at;
    let hash = entry.hash.to_hex().to_string();
    let group = group_id.clone();
    let node = node_id.clone();
    let action = if replace { "replace" } else { "add" };
    admin::change(
        &app,
        &operator,
        action,
        &group_id,
        &node_id,
        move |_, added| {
            let now = enrollment::now();
            if expires_at <= now {
                return Err(AppError::usage("this connection request expired"));
            }
            if added
                .nodes
                .iter()
                .any(|entry| entry.join_hash.as_deref() == Some(&hash))
                || added.revoked.iter().any(|entry| entry.hash == hash)
            {
                return Err(AppError::conflict(
                    "this connection request was already approved",
                ));
            }
            if replace {
                enrollment::replace_with_grant(added, &group, &node, now, hash, expires_at)
            } else {
                enrollment::add_with_grant(added, &configured, &group, &node, now, hash, expires_at)
            }
        },
    )
    .await?;
    inbox.remove(&code);
    Ok(Json(Done { done: true }))
}
