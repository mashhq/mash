use super::{ApiError, App, Identity};
use axum::{
    Json,
    extract::{Extension, State},
};

static CAPACITY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

pub(super) async fn source(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
) -> Result<Json<mash_app::analytics::Snapshot>, ApiError> {
    read(app, identity, None, None).await
}

pub(super) async fn selected(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(selection): Json<mash_app::analytics::Selection>,
) -> Result<Json<mash_app::analytics::Snapshot>, ApiError> {
    selection.validate()?;
    read(app, identity, Some(selection), None).await
}

pub(super) async fn scoped(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(scope): Json<mash_app::analytics::SnapshotScope>,
) -> Result<Json<mash_app::analytics::Snapshot>, ApiError> {
    scope.validate()?;
    read(app, identity, None, Some(scope)).await
}

async fn read(
    app: App,
    identity: Identity,
    selection: Option<mash_app::analytics::Selection>,
    scope: Option<mash_app::analytics::SnapshotScope>,
) -> Result<Json<mash_app::analytics::Snapshot>, ApiError> {
    let _permit = CAPACITY
        .acquire()
        .await
        .map_err(|_| mash_model::AppError::internal("analytics capacity unavailable"))?;
    let nodes = app
        .nodes
        .current()
        .tokens
        .values()
        .filter(|node| node.group_id == identity.group_id)
        .cloned()
        .collect();
    let snapshot = match (selection, scope) {
        (_, Some(scope)) => app.store.analytics_scoped(nodes, scope).await?,
        (Some(selection), _) => app.store.analytics_selected(nodes, selection).await?,
        (None, None) => app.store.analytics(nodes).await?,
    };
    Ok(Json(snapshot))
}
