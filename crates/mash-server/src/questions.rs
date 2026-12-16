//! A question the asking machine answered in steps, reported to the usage
//! log: its plan's shape and steps, time and model cost, and the chats it
//! cites so a forget removes the event; never its words. And the person's
//! word that an answer was wrong, which keeps the question's words (masked,
//! like any logged query) as a candidate for the evaluation's bank.
use super::usage::{Asking, Read};
use super::{ApiError, App, Identity};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};
use mash_history::history::usage::{Operation, Outcome, Reference};
use mash_protocol::shared::protocol::questions::{Feedback, Outcome as Answered, QuestionLog};

/// What the log took.
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[schemars(rename = "QuestionLogged")]
pub(crate) struct Logged {}

pub(super) async fn log(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    asking: Asking,
    input: Result<Json<QuestionLog>, JsonRejection>,
) -> Result<Json<Logged>, ApiError> {
    let Json(log) = input.map_err(|rejection| {
        ApiError(
            axum::http::StatusCode::BAD_REQUEST,
            mash_model::AppError::usage(format!("invalid question log: {}", rejection.body_text())),
        )
    })?;
    log.validate()?;
    let mut read = Read::new(Operation::Question);
    read.named = log
        .chats
        .iter()
        .map(|chat| Reference {
            node: chat.node.clone(),
            chat: Some(chat.chat_id.clone()),
            ..Reference::default()
        })
        .collect();
    read.parameters = serde_json::json!({
        "kind": "question",
        "shape": log.shape,
        "top_rung": log.top_rung,
        "not_modelled": log.not_modelled,
        "surface": log.surface,
        "planned_by": log.planned_by,
        "answered": log.outcome,
        "steps": log.steps,
        "input_tokens": log.input_tokens,
        "output_tokens": log.output_tokens,
        "requests": log.requests,
        "cost_usd": log.cost_usd,
    });
    let outcome = match log.outcome {
        Answered::Failed => Outcome::Error,
        Answered::Answered | Answered::Waiting | Answered::Clarify | Answered::Unanswerable => {
            Outcome::Ok
        }
    };
    let rows = log.steps.iter().map(|step| step.items + step.figures).sum();
    asking.reported(&app, &identity, read, log.elapsed_ms, outcome, Some(rows));
    Ok(Json(Logged {}))
}

pub(super) async fn feedback(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    asking: Asking,
    input: Result<Json<Feedback>, JsonRejection>,
) -> Result<Json<Logged>, ApiError> {
    let Json(feedback) = input.map_err(|rejection| {
        ApiError(
            axum::http::StatusCode::BAD_REQUEST,
            mash_model::AppError::usage(format!(
                "invalid question feedback: {}",
                rejection.body_text()
            )),
        )
    })?;
    feedback.validate()?;
    let mut read = Read::new(Operation::QuestionFeedback);
    read.query = Some(feedback.question.clone());
    read.parameters = serde_json::json!({
        "kind": "question_feedback",
        "verdict": "wrong",
        "shape": feedback.shape,
        "interpretation": feedback.interpretation,
        "note": feedback.note,
        "surface": feedback.surface,
        "plan": feedback.plan,
    });
    asking.reported(&app, &identity, read, 0, Outcome::Ok, None);
    Ok(Json(Logged {}))
}
