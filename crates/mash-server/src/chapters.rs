//! A chat's chapters: the places it moved on, found when they are read.
//! Their opening quotes are masked by the store, under the same policy as
//! every other read. The chat page and `view` that show them are recorded
//! in the usage log; reading the chapters alone is not.
use super::{ApiError, App, Identity, json, protocol};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_model::AppError;

pub(super) fn routes() -> aide::axum::ApiRouter<App> {
    use aide::axum::routing::post;
    aide::axum::ApiRouter::new()
        .api_route("/v1/chapters", post(read))
        .api_route("/v1/chapters/names", post(keep))
}

async fn read(
    State(app): State<App>,
    Extension(id): Extension<Identity>,
    input: Result<Json<protocol::chapters::Chapters>, JsonRejection>,
) -> Result<Json<protocol::chapters::ChatChapters>, ApiError> {
    let input = json(input)?;
    if input.chat_id.is_empty() || input.chat_id.len() > 4096 {
        return Err(AppError::usage("invalid chapters request").into());
    }
    Ok(Json(app.store.chapters(&id, input).await?))
}

async fn keep(
    State(app): State<App>,
    Extension(id): Extension<Identity>,
    input: Result<Json<protocol::chapters::ChapterNames>, JsonRejection>,
) -> Result<Json<protocol::chapters::ChatChapters>, ApiError> {
    let input = json(input)?;
    if input.chat_id.is_empty() || input.chat_id.len() > 4096 || input.chapters.len() > 64 {
        return Err(AppError::usage("invalid chapter names request").into());
    }
    Ok(Json(app.store.keep_chapter_names(&id, input).await?))
}
