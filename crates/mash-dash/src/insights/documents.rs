//! Save report scope and layout without starting model work.
mod charts;
mod generate;
mod month;
mod question;
#[cfg(test)]
mod tests;
pub(in crate::insights) mod writing;
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use mash_app::core::{
    self, Operation,
    insights::{self, document_sections, documents},
};
use std::sync::Arc;

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    month::routes(charts::routes(generate::routes(question::routes(router)))).api_route(
        "/api/insights/documents",
        post_with(
            manage,
            crate::contract::changes::<documents::Documents>(
                "/api/insights/documents",
                "Read and manage full report definitions: scope, calendar period and ordered sections. Saving does not read history or generate written content.",
            ),
        ),
    ).api_route(
        "/api/insights/documents/read",
        post_with(read_route, crate::contract::changes::<Page>(
            "/api/insights/documents/read",
            "Read a saved report revision: resolve its calendar period once, measure its scoped facts and load enabled written sections. Does not call a model or generate missing sections.",
        )),
    ).api_route(
        "/api/insights/documents/month",
        post_with(month_route, crate::contract::changes::<Page>(
            "/api/insights/documents/month",
            "Read Your month as a built-in report definition for a calendar month and IANA time zone. Does not create a saved definition or call a model.",
        )),
    )
}

#[derive(Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReadDocumentRequest")]
pub(super) struct ReadRequest {
    pub id: String,
    pub expected_revision: u64,
    pub preset: Option<documents::MonthPreset>,
}

#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ReportDocumentPage")]
pub(super) struct Page {
    pub prepared: documents::PreparedDocument,
    pub data: document_sections::Page,
}

async fn read_route(
    State(state): State<Arc<Dash>>,
    input: Result<Json<ReadRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = input else {
        return crate::json_result(Err(AppError::usage("invalid report read request")));
    };
    match read(&state, request).await {
        Ok(page) => Json(page).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn month_route(
    State(state): State<Arc<Dash>>,
    input: Result<Json<documents::MonthPreset>, JsonRejection>,
) -> Response {
    let Ok(Json(preset)) = input else {
        return crate::json_result(Err(AppError::usage("invalid month report request")));
    };
    let answer = async {
        let prepared = prepare_action(&state, documents::Action::Month { preset }).await?;
        read_prepared(&state, prepared).await
    }
    .await;
    match answer {
        Ok(page) => Json(page).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

pub(super) async fn read(state: &Dash, request: ReadRequest) -> Result<Page, AppError> {
    let prepared = prepare(state, request).await?;
    read_prepared(state, prepared).await
}

pub(super) async fn prepare(
    state: &Dash,
    request: ReadRequest,
) -> Result<documents::PreparedDocument, AppError> {
    let action = request.preset.map_or_else(
        || documents::Action::Prepare {
            id: request.id.clone(),
            expected_revision: request.expected_revision,
        },
        |preset| documents::Action::Month { preset },
    );
    let prepared = prepare_action(state, action).await?;
    if prepared.report.id != request.id || prepared.report.revision != request.expected_revision {
        return Err(AppError::usage(
            "The report identity changed. Reload it before continuing.",
        ));
    }
    Ok(prepared)
}

async fn prepare_action(
    state: &Dash,
    action: documents::Action,
) -> Result<documents::PreparedDocument, AppError> {
    let response = execute(state, insights::Request::Document(action)).await?;
    let insights::Response::Document(response) = response else {
        return Err(unexpected());
    };
    response.prepared.ok_or_else(unexpected)
}

pub(super) async fn read_prepared(
    state: &Dash,
    prepared: documents::PreparedDocument,
) -> Result<Page, AppError> {
    let response = execute(
        state,
        insights::Request::DocumentRead(Box::new(prepared.clone())),
    )
    .await?;
    let insights::Response::DocumentRead(data) = response else {
        return Err(unexpected());
    };
    Ok(Page {
        prepared,
        data: *data,
    })
}

pub(super) async fn execute(
    state: &Dash,
    request: insights::Request,
) -> Result<insights::Response, AppError> {
    match core::execute(core::Request {
        paths: state.paths.clone(),
        operation: Operation::Analytics(request),
    })
    .await?
    {
        core::Response::Analytics(answer) => Ok(answer),
        _ => Err(unexpected()),
    }
}

fn unexpected() -> AppError {
    AppError::internal("unexpected report answer")
}

async fn manage(
    State(state): State<Arc<Dash>>,
    input: Result<Json<documents::Action>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = input else {
        return crate::json_result(Err(AppError::usage("invalid report request")));
    };
    if request.writes() && !state.loopback && !state.services.managed() {
        return crate::json_result(Err(AppError::configuration(
            "report changes require a local dashboard or configured services access",
        )));
    }
    super::run(state, insights::Request::Document(request)).await
}
