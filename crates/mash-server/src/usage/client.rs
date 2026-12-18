//! Service entry points for authenticated usage outbox delivery.
use super::{ApiError, App, Identity, now_ms};
use axum::{Extension, Json, extract::State};
use mash_model::AppError;
use mash_protocol::usage::{Fence, Receipt, Upload};
use std::time::Duration;
use tokio::sync::Semaphore;

const BOUND: Duration = Duration::from_secs(3);
static DELIVERY: Semaphore = Semaphore::const_new(1);

pub(crate) async fn fence(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
) -> Result<Json<Option<Fence>>, ApiError> {
    if app.usage.sender.is_none() {
        return Ok(Json(None));
    }
    let fence = tokio::time::timeout(BOUND, app.store.history().usage_fence(&identity))
        .await
        .map_err(|_| {
            AppError::shared("Usage delivery could not read the current history fence.")
        })??;
    Ok(Json(fence))
}

pub(crate) async fn upload(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Json(batch): Json<Upload>,
) -> Result<Json<Receipt>, ApiError> {
    batch.validate()?;
    if app.usage.sender.is_none() {
        return Err(AppError::configuration("This server has turned off usage recording.").into());
    }
    let _permit = DELIVERY
        .try_acquire()
        .map_err(|_| AppError::shared("The server is already receiving usage diagnostics."))?;
    let now = now_ms();
    let receipt = tokio::time::timeout(
        BOUND,
        app.store.history().record_client_usage(
            &identity,
            batch,
            now.saturating_sub(app.usage.retention_ms),
            now.saturating_add(5 * 60 * 1000),
        ),
    )
    .await
    .map_err(|_| AppError::shared("The server did not acknowledge the usage batch in time."))??;
    Ok(Json(receipt))
}
