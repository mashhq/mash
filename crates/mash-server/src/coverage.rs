use super::{ApiError, App, Identity, json, protocol};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};

pub(super) async fn read(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<protocol::coverage::Request>, JsonRejection>,
) -> Result<Json<Vec<protocol::coverage::Member>>, ApiError> {
    Ok(Json(app.store.coverage(&identity, &json(input)?).await?))
}
