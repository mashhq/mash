//! Canonical mutations retain admission and authorization through their commit.
use super::{ApiError, App, Identity, admission};
use axum::{
    Json,
    extract::{Extension, Request, State},
};
use futures_util::FutureExt;
use mash_history::store::Store;
use mash_model::AppError;
use mash_protocol::insights::forget::Forgot;
use mash_protocol::shared::{
    activity::{Kind, Phase, Unit},
    protocol,
};
use serde::de::DeserializeOwned;
use std::future::Future;

const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

pub(super) async fn run<Input, Output, Apply, Work>(
    app: App,
    identity: Identity,
    request: Request,
    kind: Kind,
    apply: Apply,
) -> Result<Output, AppError>
where
    Input: DeserializeOwned + Send + 'static,
    Output: Send + 'static,
    Apply: FnOnce(Store, Identity, Input) -> Work + Send + 'static,
    Work: Future<Output = Result<Output, AppError>> + Send + 'static,
{
    let progress = app
        .activity
        .start(&identity.group_id, &identity.node_id, kind);
    let permit = admission::reserve(&app.uploads, &app.waiters, &progress).await?;
    admission::run(permit, async move {
        let _session = app.live.as_ref().map(|live| live.open(&identity));
        let body = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            axum::body::to_bytes(request.into_body(), MAX_BODY_BYTES),
        )
        .await
        .map_err(|_| AppError::usage("mutation upload timed out"))?
        .map_err(|_| AppError::usage("mutation request exceeds 4 MiB or could not be read"))?;
        let input = mash_search::blocking(move || {
            serde_json::from_slice::<Input>(&body)
                .map_err(|_| AppError::usage("invalid canonical mutation request"))
        })
        .await?;
        if !app.nodes.authorized(&identity) {
            return Err(AppError::credential_revoked(
                "machine authorization changed before mutation",
            ));
        }
        progress.phase(Phase::ApplyingHistory, Unit::Records);
        apply(app.store, identity, input).boxed().await
    })
    .await
}

pub(super) async fn forget(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<protocol::ForgetResult>, ApiError> {
    let runtime = app.insights.clone();
    let group = identity.group_id.clone();
    let result =
        run(
            app,
            identity,
            request,
            Kind::Forget,
            |store, identity, input: protocol::Forget| async move {
                store.forget(&identity, input).await
            },
        )
        .await?;
    // History has committed: now the Insights copies that may hold the chat.
    if result.forgotten
        && let Some(runtime) = runtime
    {
        runtime
            .forget_reflections(&group, Forgot::Chat(&result.id))
            .await;
    }
    Ok(Json(result))
}
