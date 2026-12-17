//! A report question answered through direct tools in one bounded conversation.
//! Answering does not change the report or store executable instructions.
use super::{ReadRequest, prepare};
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::rejection::JsonRejection,
    response::{IntoResponse, Response},
};
use mash_app::core::insights::documents;
use std::sync::Arc;
use types::Answer;

mod conversation;
mod progress;
mod streaming;
mod tools;
mod types;

const PATH: &str = "/api/insights/documents/question";

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportQuestionRequest")]
struct Request {
    id: String,
    expected_revision: u64,
    expected_scope_key: String,
    section_id: String,
    /// The person agreed to send the question and retrieved evidence to
    /// their configured model service.
    consent: bool,
}

/// A question section's answer, and the report's revision after it.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ReportQuestionAnswer")]
struct Answered {
    answer: Answer,
    /// The revision read; answering never modifies the report.
    revision: u64,
}

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    streaming::routes(router).api_route(
        PATH,
        post_with(
            handle,
            crate::contract::changes::<Answered>(
                PATH,
                "Answer a report question with scoped read-only tools in one bounded model conversation. Requires consent and the report's current revision and scope. No automatic retries or saved execution plans.",
            ),
        ),
    )
}

async fn handle(
    axum::extract::State(state): axum::extract::State<Arc<Dash>>,
    input: Result<Json<Request>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = input else {
        return crate::json_result(Err(AppError::usage("Invalid report question request.")));
    };
    match answer(&state, request, progress::Progress::default()).await {
        Ok(answered) => Json(answered).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

fn allowed(state: &Dash, request: &Request) -> Result<(), AppError> {
    if !state.loopback && !state.services.managed() {
        return Err(AppError::configuration(
            "Answering a report question requires a local dashboard or configured services access.",
        ));
    }
    if !request.consent {
        return Err(AppError::usage(
            "Confirm sending this question and what Mash finds to your configured model service.",
        ));
    }
    Ok(())
}

async fn answer(
    state: &Dash,
    request: Request,
    progress: progress::Progress,
) -> Result<Answered, AppError> {
    allowed(state, &request)?;
    let prepared = prepare(
        state,
        ReadRequest {
            id: request.id.clone(),
            expected_revision: request.expected_revision,
            preset: None,
        },
    )
    .await?;
    super::charts::check_scope(&prepared, &request.expected_scope_key)?;
    let section = section(&prepared, &request.section_id)?;
    let _permit = super::super::interpret::permit(state)?;
    let (configuration, assistant, token) = super::super::interpret::assistant(state).await?;
    let definition = &prepared.report.definition;
    let found = conversation::answer(
        tools::Scope {
            configuration: &configuration,
            nodes: definition.scope.nodes.clone(),
            selection: definition
                .scope
                .question_scope(&prepared.period, section.period)?,
            time_zone: definition.time_zone.clone(),
        },
        &assistant,
        &token,
        section.text,
        progress,
    )
    .await?;
    Ok(Answered {
        answer: found,
        revision: prepared.report.revision,
    })
}

struct Question {
    text: String,
    period: documents::QuestionPeriod,
}

/// The enabled question's words and time range.
fn section(prepared: &documents::PreparedDocument, section_id: &str) -> Result<Question, AppError> {
    prepared
        .report
        .definition
        .sections
        .iter()
        .find_map(|section| match section {
            documents::ReportSection::Question {
                id,
                question,
                period,
                enabled: true,
                ..
            } if id == section_id => Some(Question {
                text: question.clone(),
                period: *period,
            }),
            _ => None,
        })
        .ok_or_else(|| AppError::usage("Choose an enabled question section in this report."))
}
