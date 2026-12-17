//! A report's "your own question" section: the person's question answered
//! within the report's filters and its own time range through the question ladder, with
//! Mashy's configured model planning and reading. The plan is kept in the
//! report the first time it answers, so running it again is cheap and
//! repeatable and says the saved method ran; answers are never kept.
//! Another reading of the question is a re-ask that runs without changing
//! the report. Reading chats waits for the person to approve a budget.
use super::{ReadRequest, prepare};
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::rejection::JsonRejection,
    response::{IntoResponse, Response},
};
use mash_app::core::insights::{self, documents};
use mash_app::core::questions::{self, Answer, Plan, plan::Outcome};
use mash_app::shared::protocol::questions::Surface;
use std::sync::Arc;

mod streaming;

const PATH: &str = "/api/insights/documents/question";

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportQuestionRequest")]
struct Request {
    id: String,
    expected_revision: u64,
    expected_scope_key: String,
    section_id: String,
    /// The person agreed to send the question and what the steps find to
    /// their configured model service.
    consent: bool,
    /// The token of the budget the person approved for reading chats.
    #[serde(default)]
    approved: Option<String>,
    /// Re-ask by the kept plan's other reading, by its place.
    #[serde(default)]
    alternative: Option<usize>,
}

/// A question section's answer, and the report's revision after it.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ReportQuestionAnswer")]
struct Answered {
    answer: Answer,
    /// One more than before when the plan was just kept.
    revision: u64,
}

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    streaming::routes(router).api_route(
        PATH,
        post_with(
            handle,
            crate::contract::changes::<Answered>(
                PATH,
                "Answer a report's own-question section using its chosen time range and the report's other filters, on the person's press. Plans with the configured model once and keeps the plan in the report; runs the cheapest steps that can answer; waits for an approved budget before any model reads chats. Answers are never kept.",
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
    match answer(&state, request, questions::progress::Progress::default()).await {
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
    progress: questions::progress::Progress,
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
    let (plan, kept_at) = match (request.alternative, section.plan) {
        (Some(index), Some(kept)) => (
            Some(
                kept.alternative(index)
                    .ok_or_else(|| AppError::usage("This question has no such reading."))?,
            ),
            None,
        ),
        (Some(_), None) => {
            return Err(AppError::usage(
                "Answer the question before choosing another reading.",
            ));
        }
        (None, kept) => (kept, section.planned_at),
    };
    let first = plan.is_none();
    let _permit = super::super::interpret::permit(state)?;
    let (configuration, assistant, token) = super::super::interpret::assistant(state).await?;
    let definition = &prepared.report.definition;
    let found = questions::answer_with_progress(
        &configuration,
        questions::Request {
            question: section.text,
            nodes: definition.scope.nodes.clone(),
            scope: definition
                .scope
                .question_scope(&prepared.period, section.period)?,
            time_zone: Some(definition.time_zone.clone()),
            plan,
            approved: request.approved,
        },
        &questions::Reader::Model(super::super::model(&assistant, token)),
        questions::Asked {
            surface: Surface::Report,
            kept_at,
        },
        progress,
    )
    .await?;
    let revision = if first && found.plan.outcome == Outcome::Answer && !found.plan.steps.is_empty()
    {
        keep_plan(state, &prepared, &request.section_id, &found.plan).await?
    } else {
        prepared.report.revision
    };
    Ok(Answered {
        answer: found,
        revision,
    })
}

struct Question {
    text: String,
    plan: Option<Plan>,
    planned_at: Option<String>,
    period: documents::QuestionPeriod,
}

/// The enabled question's words, time range and kept plan.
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
                plan,
                planned_at,
                enabled: true,
                ..
            } if id == section_id => Some(Question {
                text: question.clone(),
                plan: plan.as_deref().cloned(),
                planned_at: planned_at.clone(),
                period: *period,
            }),
            _ => None,
        })
        .ok_or_else(|| AppError::usage("Choose an enabled question section in this report."))
}

/// Keep the plan in the report, against the revision it was read at.
async fn keep_plan(
    state: &Dash,
    prepared: &documents::PreparedDocument,
    section_id: &str,
    written: &Plan,
) -> Result<u64, AppError> {
    let mut definition = prepared.report.definition.clone();
    let now = jiff::Timestamp::now().to_string();
    for section in &mut definition.sections {
        if let documents::ReportSection::Question {
            id,
            plan,
            planned_at,
            ..
        } = section
            && id == section_id
        {
            *plan = Some(Box::new(written.clone()));
            *planned_at = Some(now.clone());
        }
    }
    let response = super::execute(
        state,
        insights::Request::Document(documents::Action::Save {
            definition: Box::new(definition),
            id: Some(prepared.report.id.clone()),
            expected_revision: Some(prepared.report.revision),
        }),
    )
    .await?;
    let insights::Response::Document(saved) = response else {
        return Err(AppError::internal("unexpected report answer"));
    };
    saved
        .reports
        .iter()
        .find(|report| report.id == prepared.report.id)
        .map(|report| report.revision)
        .ok_or_else(|| AppError::internal("the report was not kept"))
}
