//! Native memory operations share the service's canonical transaction boundary.
use super::{ApiError, App, Identity, json, mutations};
use axum::{
    Json,
    extract::{Extension, Request, State, rejection::JsonRejection},
};
use mash_app::{
    records,
    shared::{activity::Kind, client::records::Capture},
};

pub(super) async fn mutate(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<records::Receipt>, ApiError> {
    mutations::run(
        app,
        identity,
        request,
        Kind::Memory,
        |store, identity, input: records::Mutation| async move {
            store.mutate_record(&identity, input).await
        },
    )
    .await
    .map(Json)
    .map_err(Into::into)
}

pub(super) async fn extract(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<records::extraction::Result>, ApiError> {
    mutations::run(
        app,
        identity,
        request,
        Kind::Memory,
        |store, identity, input: records::extraction::Request| async move {
            store.extract_records(&identity, input).await
        },
    )
    .await
    .map(Json)
    .map_err(Into::into)
}

pub(super) async fn capture(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Capture>, JsonRejection>,
) -> Result<Json<records::capture::Response>, ApiError> {
    let input = json(input)?;
    Ok(Json(
        app.store
            .record_capture(&identity, input.policy, input.request)
            .await?,
    ))
}

pub(super) async fn matches(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<records::matches::Request>, JsonRejection>,
) -> Result<Json<records::matches::Response>, ApiError> {
    Ok(Json(
        app.store.record_matches(&identity, json(input)?).await?,
    ))
}

pub(super) async fn extraction(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<records::extraction::Inspect>, JsonRejection>,
) -> Result<Json<records::extraction::State>, ApiError> {
    Ok(Json(
        app.store
            .extraction_checkpoint(&identity, json(input)?)
            .await?,
    ))
}

pub(super) async fn recall(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<records::recall::Request>, JsonRejection>,
) -> Result<Json<records::recall::Response>, ApiError> {
    Ok(Json(
        app.store.recall_records(&identity, json(input)?).await?,
    ))
}
