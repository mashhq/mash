use super::{ApiError, App, Identity, json, protocol};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};

pub(super) async fn read(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    client: Option<Extension<super::window::Client>>,
    input: Result<Json<protocol::coverage::Request>, JsonRejection>,
) -> Result<Json<super::window::Named<Vec<protocol::coverage::Member>>>, ApiError> {
    let members = app.store.coverage(&identity, &json(input)?).await?;
    Ok(Json(super::window::Named::new(client.as_deref(), members)))
}
