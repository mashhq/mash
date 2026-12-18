//! Relay monthly writing requests to the authenticated Mash service.
use super::writing;
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use mash_app::core::insights::{documents::MonthPreset, report_writing::Action};
use std::sync::Arc;

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route("/api/insights/documents/month/generate", post_with(generate_route,
        crate::contract::changes::<writing::Status>("/api/insights/documents/month/generate",
            "Start the first writing of a monthly report. Existing or stale sections are never rewritten automatically. One shared token allowance covers independent section attempts; failures require explicit section retries.")))
        .api_route("/api/insights/documents/month/writing", post_with(status_route,
        crate::contract::changes::<writing::Status>("/api/insights/documents/month/writing",
            "Read automatic monthly writing status without reading dialogue or calling a model.")))
}

async fn generate_route(
    State(state): State<Arc<Dash>>,
    input: Result<Json<MonthPreset>, JsonRejection>,
) -> Response {
    let Ok(Json(preset)) = input else {
        return crate::json_result(Err(AppError::usage("Invalid monthly report request.")));
    };
    match writing::send(&state, true, |require_decisions| Action::StartMonth {
        preset,
        require_decisions,
    })
    .await
    {
        Ok(status) => Json(status).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn status_route(
    State(state): State<Arc<Dash>>,
    input: Result<Json<MonthPreset>, JsonRejection>,
) -> Response {
    let Ok(Json(preset)) = input else {
        return crate::json_result(Err(AppError::usage("Invalid monthly report request.")));
    };
    match writing::send(&state, false, |_| Action::MonthStatus { preset }).await {
        Ok(status) => Json(status).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}
