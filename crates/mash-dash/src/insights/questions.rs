//! The person's saved questions and their word on answers: save a
//! question's method (asked again, or from an answer they liked), list and
//! delete saved ones, and say an answer was wrong, which keeps it for the
//! evaluation's question bank and changes nothing else. Saving and
//! deleting are changes, held where settings changes are.
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use mash_app::config;
use mash_app::core::questions::{self, Plan, saved};
use mash_app::shared::protocol::questions::Surface;
use std::sync::Arc;

/// The configured model, as the question ladder uses it: `model` plans and
/// tests relevance; `reflection_model` reads and writes.
pub(crate) fn model(assistant: &config::Assistant, token: String) -> questions::Model {
    questions::Model {
        base_url: assistant.base_url.clone(),
        token,
        model: assistant.model.clone(),
        strong: assistant.reflection_model().to_owned(),
        reasoning_effort: assistant.reasoning_effort,
    }
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SaveQuestionRequest")]
struct Save {
    question: String,
    plan: Box<Plan>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "SavedQuestionsRequest")]
enum Saved {
    List,
    Delete { id: String },
}

#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "SavedQuestions")]
struct Listed {
    questions: Vec<saved::SavedMethod>,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "WrongAnswerRequest")]
struct Wrong {
    question: String,
    plan: Box<Plan>,
    #[serde(default)]
    note: Option<String>,
}

#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "WrongAnswerNoted")]
struct Noted {}

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use crate::contract::changes;
    router
        .api_route(
            "/api/insights/questions/save",
            post_with(save, changes::<saved::SavedMethod>(
                "/api/insights/questions/save",
                "Save a question's method, at the person's request. A method of the same shape gains the phrasing instead. Saves no answer.",
            )),
        )
        .api_route(
            "/api/insights/questions/saved",
            post_with(listed, changes::<Listed>(
                "/api/insights/questions/saved",
                "List the saved questions, or delete one by id.",
            )),
        )
        .api_route(
            "/api/insights/questions/wrong",
            post_with(wrong, changes::<Noted>(
                "/api/insights/questions/wrong",
                "Note that an answer was wrong, for the evaluation's question bank. Changes no prompt, plan or saved question.",
            )),
        )
}

async fn configuration(state: &Dash) -> Result<config::ResolvedConfig, AppError> {
    let path = state.paths.config.clone();
    tokio::task::spawn_blocking(move || config::load(path.as_deref()))
        .await
        .map_err(|_| AppError::internal("load the configuration"))?
}

fn may_change(state: &Dash) -> Result<(), AppError> {
    if !state.loopback && !state.services.managed() {
        return Err(AppError::configuration(
            "Saving questions requires a local dashboard or configured services access.",
        ));
    }
    Ok(())
}

async fn save(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Save>, JsonRejection>,
) -> Response {
    let answer = async {
        let Json(input) = input.map_err(|_| AppError::usage("Invalid saved question."))?;
        may_change(&state)?;
        let configuration = configuration(&state).await?;
        saved::save(
            &configuration,
            &input.question,
            &input.plan,
            saved::SavedBy::Person,
        )
        .await
    }
    .await;
    match answer {
        Ok(saved) => Json(saved).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn listed(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Saved>, JsonRejection>,
) -> Response {
    let answer = async {
        let Json(input) = input.map_err(|_| AppError::usage("Invalid saved questions request."))?;
        let configuration = configuration(&state).await?;
        if let Saved::Delete { id } = input {
            may_change(&state)?;
            saved::delete(&configuration, &id).await?;
        }
        Ok::<_, AppError>(Listed {
            questions: saved::list(&configuration).await?,
        })
    }
    .await;
    match answer {
        Ok(listed) => Json(listed).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn wrong(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Wrong>, JsonRejection>,
) -> Response {
    let answer = async {
        let Json(input) = input.map_err(|_| AppError::usage("Invalid feedback."))?;
        let configuration = configuration(&state).await?;
        questions::shapes::wrong(
            &configuration,
            &input.question,
            &input.plan,
            input.note,
            Surface::Report,
        )
        .await?;
        Ok::<_, AppError>(Noted {})
    }
    .await;
    match answer {
        Ok(noted) => Json(noted).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}
