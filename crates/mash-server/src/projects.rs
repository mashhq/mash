//! Projects: what the group's chats and memory belong to. Listing reads;
//! observing a client's checkout may attach an identifier the rules allow;
//! a change is one of the person's decisions and holds the whole group.
use super::{ApiError, App, Identity, json, mutations};
use axum::{
    Json,
    extract::{Extension, Request, State, rejection::JsonRejection},
};
use mash_app::{projects, shared::activity::Kind};

pub(super) async fn list(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<projects::List>, JsonRejection>,
) -> Result<Json<projects::Listing>, ApiError> {
    Ok(Json(
        app.store.list_projects(&identity, json(input)?).await?,
    ))
}

pub(super) async fn observe(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<projects::Place>, JsonRejection>,
) -> Result<Json<projects::Observed>, ApiError> {
    Ok(Json(
        app.store.observe_place(&identity, json(input)?).await?,
    ))
}

pub(super) async fn change(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<projects::Changed>, ApiError> {
    mutations::run(
        app,
        identity,
        request,
        Kind::Memory,
        |store, identity, input: projects::Change| async move {
            store.change_project(&identity, input).await
        },
    )
    .await
    .map(Json)
    .map_err(Into::into)
}
