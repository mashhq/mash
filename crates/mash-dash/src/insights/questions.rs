//! Save, list and delete reusable question wording. Mutations are held
//! where settings changes are; answers and execution plans are never saved.
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use mash_app::config;
use mash_app::core::saved_questions as saved;
use std::sync::Arc;

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SaveQuestionRequest")]
struct Save {
    question: String,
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
    questions: Vec<saved::SavedQuestion>,
}

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use crate::contract::changes;
    router
        .api_route(
            "/api/insights/questions/save",
            post_with(
                save,
                changes::<saved::SavedQuestion>(
                    "/api/insights/questions/save",
                    "Save reusable question wording at the person's request. Saves no answer.",
                ),
            ),
        )
        .api_route(
            "/api/insights/questions/saved",
            post_with(
                listed,
                changes::<Listed>(
                    "/api/insights/questions/saved",
                    "List the saved questions, or delete one by id.",
                ),
            ),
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
        saved::save(&configuration, &input.question, saved::SavedBy::Person).await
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
