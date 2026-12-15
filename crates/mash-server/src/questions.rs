//! A question the asking machine answered in steps, reported to the usage
//! log: its words (masked, like any logged query), its plan's steps, time
//! and model cost, and the chats it cites so a forget removes the event.
use super::usage::{Asking, Read};
use super::{ApiError, App, Identity};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};
use mash_app::service_usage::{Operation, Outcome, Reference};
use mash_app::shared::protocol::questions::{Outcome as Answered, QuestionLog};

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
    read.query = Some(log.question.clone());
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
        Answered::Answered | Answered::Waiting => Outcome::Ok,
    };
    let rows = log.steps.iter().map(|step| step.items + step.figures).sum();
    asking.reported(&app, &identity, read, log.elapsed_ms, outcome, Some(rows));
    Ok(Json(Logged {}))
}
