//! A chart uses the prepared report period and its pinned chart definition.
use super::{ReadRequest, execute, prepare};
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use mash_app::core::insights::{self, document_charts, documents::PreparedDocument};
use std::sync::Arc;

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReadReportChart")]
struct Request {
    id: String,
    expected_revision: u64,
    section_id: String,
    expected_scope_key: String,
    expected_source_revision: String,
    preset: Option<mash_app::core::insights::documents::MonthPreset>,
    hour: Option<document_charts::ActivityHour>,
}

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route("/api/insights/documents/chart", post_with(handle,
        crate::contract::changes::<document_charts::ResultSet>(
            "/api/insights/documents/chart",
            "Read a built-in activity/chart-map section or a pinned saved chart under the report's scope and resolved period. Existing saved-chart filters narrow that scope; disjoint filters fail closed. Refuses results if the report's history revision changed.",
        )))
}

async fn handle(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Request>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = input else {
        return crate::json_result(Err(AppError::usage("Invalid report chart request.")));
    };
    match read(&state, request).await {
        Ok(result) => Json(result).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn read(state: &Dash, request: Request) -> Result<document_charts::ResultSet, AppError> {
    let prepared = prepare(
        state,
        ReadRequest {
            id: request.id,
            expected_revision: request.expected_revision,
            preset: request.preset,
        },
    )
    .await?;
    check_scope(&prepared, &request.expected_scope_key)?;
    let result = execute(
        state,
        insights::Request::DocumentChart(Box::new(document_charts::Request {
            prepared,
            section_id: request.section_id,
            expected_source_revision: request.expected_source_revision,
            hour: request.hour,
        })),
    )
    .await?;
    let insights::Response::DocumentChart(result) = result else {
        return Err(AppError::internal("Unexpected report chart answer."));
    };
    Ok(*result)
}

pub(super) fn check_scope(prepared: &PreparedDocument, expected: &str) -> Result<(), AppError> {
    if prepared.scope_key != expected {
        return Err(AppError::usage(
            "The report's scope or relative period changed. Reload it before continuing.",
        ));
    }
    Ok(())
}
