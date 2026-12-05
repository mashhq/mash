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
    read(app, identity, None, None, None).await
}

pub(super) async fn selected(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(selection): Json<mash_app::analytics::Selection>,
) -> Result<Json<mash_app::analytics::Snapshot>, ApiError> {
    selection.validate()?;
    read(app, identity, Some(selection), None, None).await
}

pub(super) async fn scoped(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(scope): Json<mash_app::analytics::SnapshotScope>,
) -> Result<Json<mash_app::analytics::Snapshot>, ApiError> {
    scope.validate()?;
    read(app, identity, None, Some(scope), None).await
}

pub(super) async fn planned(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(plan): Json<mash_app::analytics::ReadPlan>,
) -> Result<Json<mash_app::analytics::Snapshot>, ApiError> {
    plan.validate()?;
    read(app, identity, None, None, Some(plan)).await
}

async fn read(
    app: App,
    identity: Identity,
    selection: Option<mash_app::analytics::Selection>,
    scope: Option<mash_app::analytics::SnapshotScope>,
    plan: Option<mash_app::analytics::ReadPlan>,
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
    let snapshot = match (selection, scope, plan) {
        (_, _, Some(plan)) => app.store.analytics_planned(nodes, plan).await?,
        (_, Some(scope), _) => app.store.analytics_scoped(nodes, scope).await?,
        (Some(selection), _, _) => app.store.analytics_selected(nodes, selection).await?,
        (None, None, None) => app.store.analytics(nodes).await?,
    };
    Ok(Json(snapshot))
}
