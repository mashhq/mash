//! One chat's typed references: the pull requests, issues, commits and files
//! it touched, each with its evidence message. Only identifiers are sent,
//! never the tool output they were taken from. Like chapters, reading them
//! alone is not recorded in the usage log.
use super::{ApiError, App, Identity, json, protocol};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_model::AppError;

pub(super) fn routes() -> aide::axum::ApiRouter<App> {
    use aide::axum::routing::post;
    aide::axum::ApiRouter::new().api_route("/v1/references", post(read))
}

async fn read(
    State(app): State<App>,
    Extension(id): Extension<Identity>,
    input: Result<Json<protocol::references::Request>, JsonRejection>,
) -> Result<Json<protocol::references::ChatReferences>, ApiError> {
    let input = json(input)?;
    if input.chat_id.is_empty() || input.chat_id.len() > 4096 {
        return Err(AppError::usage("invalid references request").into());
    }
    Ok(Json(app.store.chat_references(&id, &input).await?))
}
