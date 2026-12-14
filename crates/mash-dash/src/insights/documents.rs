//! Save report scope and layout without starting model work.
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::Response,
};
use mash_app::core::insights::{self, documents};
use std::sync::Arc;

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route(
        "/api/insights/documents",
        post_with(
            manage,
            crate::contract::changes::<documents::Documents>(
                "/api/insights/documents",
                "Read and manage full report definitions: scope, calendar period and ordered sections. Saving does not read history or generate written content.",
            ),
        ),
    )
}

async fn manage(
    State(state): State<Arc<Dash>>,
    input: Result<Json<documents::Action>, JsonRejection>,
) -> Response {
    let request = match input {
        Ok(Json(request)) => request,
        Err(_) => return crate::json_result(Err(AppError::usage("invalid report request"))),
    };
    if request.writes() && !state.loopback && !state.services.managed() {
        return crate::json_result(Err(AppError::configuration(
            "report changes require a local dashboard or configured services access",
        )));
    }
    super::run(state, insights::Request::Document(request)).await
}
