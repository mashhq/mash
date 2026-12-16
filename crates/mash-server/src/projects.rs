//! Projects: what the group's chats and memory belong to. Listing reads;
//! observing a client's checkout may attach an identifier the rules allow;
//! a change is one of the person's decisions and holds the whole group.
use super::{ApiError, App, Identity, json, mutations};
use axum::{
    Json,
    extract::{Extension, Request, State, rejection::JsonRejection},
};
use mash_protocol::shared::activity::Kind;
use mash_storage::projects;

/// The routes for projects and for moving records between them.
pub(super) fn routes() -> aide::axum::ApiRouter<App> {
    use aide::axum::routing::{post, post_with};
    aide::axum::ApiRouter::new()
        .api_route(
            "/v1/records/move",
            post_with(relocate, |operation| {
                operation.input::<Json<mash_storage::records::moving::Request>>()
            }),
        )
        .api_route("/v1/projects", post(list))
        .api_route("/v1/projects/observe", post(observe))
        .api_route(
            "/v1/projects/change",
            post_with(change, |operation| {
                operation.input::<Json<projects::Change>>()
            }),
        )
}

async fn list(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<projects::List>, JsonRejection>,
) -> Result<Json<projects::Listing>, ApiError> {
    Ok(Json(
        app.store.list_projects(&identity, json(input)?).await?,
    ))
}

async fn observe(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<projects::Place>, JsonRejection>,
) -> Result<Json<projects::Observed>, ApiError> {
    Ok(Json(
        app.store.observe_place(&identity, json(input)?).await?,
    ))
}

async fn change(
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

/// Preview a move of records, or carry out the one a preview named. A
/// preview reads, but both arrive here so one route has one contract.
async fn relocate(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<mash_storage::records::moving::Response>, ApiError> {
    mutations::run(
        app,
        identity,
        request,
        Kind::Memory,
        |store, identity, input: mash_storage::records::moving::Request| async move {
            store.move_records(&identity, input).await
        },
    )
    .await
    .map(Json)
    .map_err(Into::into)
}
