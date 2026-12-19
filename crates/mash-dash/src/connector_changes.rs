//! Revision-bound lifecycle controls for the local connector watcher.
use super::{Dash, contract, core::connector_control, json_result};
use aide::axum::{
    ApiRouter,
    routing::{get_with, post_with},
};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use mash_model::{AppError, ErrorKind};
use std::sync::Arc;

const PATH: &str = "/api/services/connectors";
const PACKAGES: &str = "/api/services/connector-packages";

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router
        .api_route(
            PATH,
            post_with(
                change,
                contract::changes::<connector_control::ConnectorControl>(
                    PATH,
                    "Enable, disable or restart a configured connector on this machine.",
                ),
            ),
        )
        .api_route(
            PACKAGES,
            get_with(
                list_packages,
                contract::reads::<PackageOffers>(
                    PACKAGES,
                    "Review staged signed connector packages on this machine.",
                ),
            )
            .post_with(
                install_package,
                contract::changes::<connector_control::Installed>(
                    PACKAGES,
                    "Activate a reviewed signed connector package.",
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
    if !editable(&state) {
        return forbidden();
    }
    let Ok(Json(change)) = input else {
        return json_result(Err(AppError::usage("invalid connector change")));
    };
    result(
        connector_control::change(
            state.paths.clone(),
            change.id,
            change.action,
            Some(change.generation),
        )
        .await,
    )
}

#[derive(serde::Serialize, schemars::JsonSchema)]
struct PackageOffers {
    #[serde(flatten)]
    offers: connector_control::StagedConnectors,
    editable: bool,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct PackageReview {
    id: String,
    review: String,
}

async fn list_packages(State(state): State<Arc<Dash>>) -> Response {
    result(
        connector_control::staged_packages(state.paths.clone())
            .await
            .map(|offers| PackageOffers {
                offers,
                editable: editable(&state),
            }),
    )
}

async fn install_package(
    State(state): State<Arc<Dash>>,
    input: Result<Json<PackageReview>, JsonRejection>,
) -> Response {
    if !editable(&state) {
        return forbidden();
    }
    let Ok(Json(input)) = input else {
        return json_result(Err(AppError::usage("invalid connector package review")));
    };
    result(connector_control::activate_staged(state.paths.clone(), input.id, input.review).await)
}

fn editable(state: &Dash) -> bool {
    state.loopback || state.services.managed()
}

fn forbidden() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(AppError::configuration(
            "changing a connector remotely requires a services configuration",
        )),
    )
        .into_response()
}

fn result<T: serde::Serialize>(result: Result<T, AppError>) -> Response {
    match result {
        Ok(control) => Json(control).into_response(),
        Err(error) if error.error.kind == ErrorKind::Conflict => {
            (StatusCode::CONFLICT, Json(error)).into_response()
        }
        Err(error) => json_result(Err(error)),
    }
}
