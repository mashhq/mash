use super::{ApiError, App, Identity};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
};
use mash_app::analytics;

fn nodes(app: &App, identity: &Identity) -> Vec<String> {
    app.nodes
        .current()
        .tokens
        .values()
        .filter(|node| node.group_id == identity.group_id)
        .map(|node| node.node_id.clone())
        .collect()
}

pub(super) async fn source(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(input): Json<analytics::SourceQuery>,
) -> Result<Json<analytics::Dataset>, ApiError> {
    Ok(Json(
        app.store
            .history()
            .analytics_source(&identity, &nodes(&app, &identity), &input)
            .await?,
    ))
}

pub(super) async fn revision(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(input): Json<analytics::RevisionQuery>,
) -> Result<Json<analytics::Revision>, ApiError> {
    Ok(Json(
        app.store
            .history()
            .analytics_revision(&identity, &nodes(&app, &identity), &input)
            .await?,
    ))
}

pub(super) async fn catalog(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(input): Json<analytics::RevisionQuery>,
) -> Result<Json<analytics::Catalog>, ApiError> {
    Ok(Json(
        app.store
            .history()
            .analytics_catalog(&identity, &nodes(&app, &identity), &input)
            .await?,
    ))
}

pub(super) async fn schema() -> Json<analytics::Schema> {
    Json(analytics::schema())
}

pub(super) async fn query(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(input): Json<analytics::Query>,
) -> Result<Json<analytics::ResultSet>, ApiError> {
    Ok(Json(
        app.store
            .history()
            .analyze(&identity, &nodes(&app, &identity), &input)
            .await?,
    ))
}

pub(super) async fn builder_catalog() -> Json<analytics::builder::Catalog> {
    Json(analytics::builder::catalog())
}

pub(super) async fn builder_inspect(
    input: Result<Json<analytics::builder::Request>, JsonRejection>,
) -> Result<Json<analytics::builder::Inspection>, ApiError> {
    let input = super::json(input)?;
    Ok(Json(
        mash_app::blocking(move || analytics::builder::compile(&input)).await?,
    ))
}

pub(super) async fn builder_query(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<analytics::builder::Request>, JsonRejection>,
) -> Result<Json<analytics::BuilderResponse>, ApiError> {
    let input = super::json(input)?;
    Ok(Json(
        app.store
            .history()
            .analyze_builder(&identity, &nodes(&app, &identity), input)
            .await?,
    ))
}
