//! Local service actions and their operation receipts.
use super::{MachineSelection, error, model, operations, plugin};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use std::sync::Arc;

pub(super) async fn action(
    State(state): State<Arc<super::super::Dash>>,
    input: Result<axum::Json<operations::ActionRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Ok(axum::Json(request)) = input else {
        return error(StatusCode::BAD_REQUEST, "Invalid service action request");
    };
    if !operations::valid_id(&request.request_id) {
        return error(StatusCode::BAD_REQUEST, "Invalid operation request ID");
    }
    if request.machine != state.services.local_id() {
        return error(
            StatusCode::NOT_FOUND,
            "This dashboard manages only its own machine",
        );
    }
    if request.action == model::Action::ReinstallPlugin {
        return plugin::reinstall(&state, request);
    }
    let Some(service) = state
        .services
        .config
        .as_ref()
        .and_then(|c| {
            c.services
                .iter()
                .find(|s| format!("managed-{}", s.id) == request.service)
        })
        .cloned()
    else {
        return error(
            StatusCode::NOT_FOUND,
            "This service is not a configured control target",
        );
    };
    let Some(directory) = state.services.directory.clone() else {
        return error(StatusCode::FORBIDDEN, "Service control is not configured");
    };
    // The operation survives a disconnected browser request. Its durable receipt
    // makes an interrupted server process distinguishable from a safe retry.
    match tokio::spawn(operations::execute(directory, service, request)).await {
        Ok(Ok(operation)) => axum::Json(operation).into_response(),
        Ok(Err(message)) => error(StatusCode::CONFLICT, &message),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Operation worker stopped; check history before acting again",
        ),
    }
}

pub(super) async fn history(
    State(state): State<Arc<super::super::Dash>>,
    Query(selection): Query<MachineSelection>,
) -> Response {
    if selection.machine != state.services.local_id() {
        return error(
            StatusCode::NOT_FOUND,
            "This dashboard manages only its own machine",
        );
    }
    let mut records = state.services.plugin_runs.history();
    if let Some(directory) = state.services.directory.clone() {
        match tokio::task::spawn_blocking(move || operations::history(&directory)).await {
            Ok(Ok(receipts)) => records.extend(receipts),
            _ => {
                return error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Could not read operation history",
                );
            }
        }
    }
    records.sort_by_key(|record| std::cmp::Reverse(record.requested_at));
    axum::Json(records).into_response()
}
