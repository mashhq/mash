use super::{ApiError, App, Identity, json};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};
use mash_app::shared::{self, protocol};

pub(super) async fn search(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<protocol::Search>, JsonRejection>,
) -> Result<Json<protocol::Candidates>, ApiError> {
    let mut candidates = app.store.search(&identity, json(input)?).await?;
    shared::prepare_candidates(&mut candidates, app.store.responses());
    Ok(Json(candidates))
}

pub(super) async fn typing(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<protocol::Search>, JsonRejection>,
) -> Result<Json<protocol::Candidates>, ApiError> {
    let mut candidates = app.store.search_typing(&identity, json(input)?).await?;
    shared::prepare_candidates(&mut candidates, app.store.responses());
    Ok(Json(candidates))
}
