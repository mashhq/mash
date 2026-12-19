//! Revision-bound lifecycle controls for the local connector watcher.
use super::{Dash, contract, core::connector_control, json_result};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use mash_model::{AppError, ErrorKind};
use std::sync::Arc;

const PATH: &str = "/api/services/connectors";

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route(
        PATH,
        post_with(
            change,
            contract::changes::<connector_control::ConnectorControl>(
                PATH,
                "Enable, disable or restart a configured connector on this machine.",
            ),
        ),
    )
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ConnectorChange {
    id: String,
    action: connector_control::ConnectorAction,
    generation: u32,
}

async fn change(
    State(state): State<Arc<Dash>>,
    input: Result<Json<ConnectorChange>, JsonRejection>,
) -> Response {
    if !state.loopback && !state.services.managed() {
        return (
            StatusCode::FORBIDDEN,
            Json(AppError::configuration(
                "changing a connector remotely requires a services configuration",
            )),
        )
            .into_response();
    }
    let Ok(Json(change)) = input else {
        return json_result(Err(AppError::usage("invalid connector change")));
    };
    match connector_control::change(
        state.paths.clone(),
        change.id,
        change.action,
        Some(change.generation),
    )
    .await
    {
        Ok(control) => Json(control).into_response(),
        Err(error) if error.error.kind == ErrorKind::Conflict => {
            (StatusCode::CONFLICT, Json(error)).into_response()
        }
        Err(error) => json_result(Err(error)),
    }
}
