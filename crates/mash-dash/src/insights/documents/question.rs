//! A report's "your own question" section: the person's question answered
//! within the report's scope and period through the question ladder, with
//! Mashy's configured model planning and reading. The plan is kept in the
//! report once written, and the answer in the report's storage, so opening
//! the report again reads it and running it again is cheap and repeatable.
//! Reading chats themselves waits for the person to approve an estimate.
use super::{ReadRequest, prepare};
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::rejection::JsonRejection,
    response::{IntoResponse, Response},
};
use mash_app::core::insights::{self, documents};
use mash_app::core::questions::{self, Answer, Plan};
use mash_app::shared::protocol::questions::Surface;
use std::sync::Arc;

const PATH: &str = "/api/insights/documents/question";

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportQuestionRequest")]
struct Request {
    id: String,
    expected_revision: u64,
    expected_scope_key: String,
    section_id: String,
    /// False reads the kept answer; true answers the question now.
    run: bool,
    /// The person agreed to send the question and what the steps find to
    /// their configured model service.
    consent: bool,
    /// The token of the estimate the person approved for reading chats.
    approved: Option<String>,
}

/// A question section's answer and where it stands.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ReportQuestionAnswer")]
struct Answered {
    /// `none` before it is first answered; `stale` when the question, plan
    /// or history changed since.
    state: Standing,
    #[serde(skip_serializing_if = "Option::is_none")]
    answer: Option<Answer>,
    /// The report's revision now: one more when the plan was just kept.
    revision: u64,
}

#[derive(serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ReportQuestionState")]
enum Standing {
    None,
    Current,
    Stale,
}

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route(
        PATH,
        post_with(
            handle,
            crate::contract::changes::<Answered>(
                PATH,
                "Read or answer a report's own-question section within its scope and period. Reading calls no model. Answering needs consent, plans with the configured model once and keeps the plan in the report, runs the cheapest steps that can answer, and waits for an approved estimate before any model reads chats.",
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
    match answer(&state, request).await {
        Ok(answered) => Json(answered).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn answer(state: &Dash, request: Request) -> Result<Answered, AppError> {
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
    let (question, plan) = section(&prepared, &request.section_id)?;
    let definition = &prepared.report.definition;
    let nodes = definition.scope.nodes.clone();
    let key = questions::saved::section_key(&prepared.scope_key, &request.section_id);
    if !request.run {
        let path = state.paths.config.clone();
        let configuration =
            tokio::task::spawn_blocking(move || mash_app::config::load(path.as_deref()))
                .await
                .map_err(|_| AppError::internal("load the configuration"))??;
        let kept = questions::kept(&configuration, &key, &question, plan.as_ref(), nodes).await?;
        return Ok(match kept {
            Some((answer, current)) => Answered {
                state: if current {
                    Standing::Current
                } else {
                    Standing::Stale
                },
                answer: Some(answer),
                revision: prepared.report.revision,
            },
            None => Answered {
                state: Standing::None,
                answer: None,
                revision: prepared.report.revision,
            },
        });
    }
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
    let _permit = super::super::interpret::permit(state)?;
    let (configuration, assistant, token) = super::super::interpret::assistant(state).await?;
    let found = questions::answer(
        &configuration,
        questions::Request {
            question: question.clone(),
            nodes,
            scope: definition.scope.query_scope(&prepared.period)?,
            time_zone: Some(definition.time_zone.clone()),
            plan: plan.clone(),
            approved: request.approved,
        },
        &questions::Reader::Model(questions::Model {
            base_url: assistant.base_url.clone(),
            token,
            model: assistant.model.clone(),
            reasoning_effort: assistant.reasoning_effort,
        }),
        questions::Asked {
            surface: Surface::Report,
            keep: Some(key),
        },
    )
    .await?;
    let revision = if plan.is_none() {
        keep_plan(state, &prepared, &request.section_id, &found.plan).await?
    } else {
        prepared.report.revision
    };
    Ok(Answered {
        state: Standing::Current,
        answer: Some(found),
        revision,
    })
}

/// The enabled question section's words and kept plan.
fn section(
    prepared: &documents::PreparedDocument,
    section_id: &str,
) -> Result<(String, Option<Plan>), AppError> {
    prepared
        .report
        .definition
        .sections
        .iter()
        .find_map(|section| match section {
            documents::ReportSection::Question {
                id,
                question,
                plan,
                enabled: true,
                ..
            } if id == section_id => Some((question.clone(), plan.clone())),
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
    for section in &mut definition.sections {
        if let documents::ReportSection::Question { id, plan, .. } = section
            && id == section_id
        {
            *plan = Some(written.clone());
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
