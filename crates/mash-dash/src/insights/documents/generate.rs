//! Explicit generation and read-only polling of one report section.
use super::{ReadRequest, prepare, writing};
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use mash_app::core::insights::documents::{PreparedDocument, ReportSection, ReportSectionKind};
use std::sync::Arc;

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "GenerateReportSection")]
struct Request {
    id: String,
    expected_revision: u64,
    expected_scope_key: String,
    section_id: String,
    consent: bool,
    attempt: String,
    preset: Option<mash_app::core::insights::documents::MonthPreset>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportSectionStatusRequest")]
struct StatusRequest {
    id: String,
    expected_revision: u64,
    expected_scope_key: String,
    section_id: String,
    preset: Option<mash_app::core::insights::documents::MonthPreset>,
}

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route("/api/insights/documents/generate", post_with(handle,
        crate::contract::changes::<writing::Status>(
            "/api/insights/documents/generate",
            "Explicitly start one report section with a unique attempt ID. Repeated IDs return their status, never resubmit. Runs independently of the browser request, with scoped lookups and at most one correction.",
        )))
        .api_route("/api/insights/documents/writing", post_with(status,
            crate::contract::changes::<writing::Status>(
                "/api/insights/documents/writing",
                "Read the latest writing status for a report section. Does not read dialogue or call a model. Failures stay until explicitly retried with a new attempt ID.",
            )))
}

async fn handle(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Request>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = input else {
        return crate::json_result(Err(AppError::usage("Invalid section generation request.")));
    };
    match run(state, request).await {
        Ok(result) => Json(result).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn run(state: Arc<Dash>, request: Request) -> Result<writing::Status, AppError> {
    if !request.consent {
        return Err(AppError::usage(
            "Confirm sending this report's selected history to your configured model service.",
        ));
    }
    let prepared = prepare(
        &state,
        ReadRequest {
            id: request.id,
            expected_revision: request.expected_revision,
            preset: request.preset,
        },
    )
    .await?;
    super::charts::check_scope(&prepared, &request.expected_scope_key)?;
    let kind = kind(&prepared, &request.section_id)?;
    writing::start(state, prepared, kind, request.attempt).await
}

async fn status(
    State(state): State<Arc<Dash>>,
    input: Result<Json<StatusRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = input else {
        return crate::json_result(Err(AppError::usage("Invalid section status request.")));
    };
    let answer = async {
        let prepared = prepare(
            &state,
            ReadRequest {
                id: request.id,
                expected_revision: request.expected_revision,
                preset: request.preset,
            },
        )
        .await?;
        super::charts::check_scope(&prepared, &request.expected_scope_key)?;
        let kind = kind(&prepared, &request.section_id)?;
        Ok::<_, AppError>(
            state
                .reflections
                .reports
                .status(&writing::key(&prepared, kind)),
        )
    }
    .await;
    match answer {
        Ok(result) => Json(result).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

pub(super) fn kind(
    prepared: &PreparedDocument,
    section_id: &str,
) -> Result<ReportSectionKind, AppError> {
    prepared
        .report
        .definition
        .sections
        .iter()
        .find_map(|section| match section {
            ReportSection::Builtin {
                id,
                kind,
                enabled: true,
                ..
            } if id == section_id && written(*kind) => Some(*kind),
            _ => None,
        })
        .ok_or_else(|| AppError::usage("Choose an enabled written report section."))
}

fn written(kind: ReportSectionKind) -> bool {
    use ReportSectionKind as Kind;
    matches!(
        kind,
        Kind::Summary
            | Kind::Topics
            | Kind::Priorities
            | Kind::Observations
            | Kind::Projects
            | Kind::Friction
            | Kind::Automations
            | Kind::Questions
            | Kind::TimePattern
    )
}
