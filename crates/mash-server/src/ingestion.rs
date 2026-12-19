//! Bounded canonical delivery with transactionally replayable receipts.
use super::{ApiError, App, Identity, admission};
use axum::{
    Json,
    extract::{Extension, Request, State},
};
use futures_util::FutureExt;
use mash_ingest::ingestion::{MAX_COMMAND_BYTES, Receipt, Upload};
use mash_model::AppError;
use mash_protocol::shared::activity::{Kind, Phase, Unit};
use tracing::Instrument as _;

pub(super) async fn receive(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<Receipt>, ApiError> {
    let progress = app
        .activity
        .start(&identity.group_id, &identity.node_id, Kind::Publication);
    let permit = admission::reserve(&app.uploads, &app.waiters, &progress)
        .instrument(tracing::info_span!("ingestion_admission"))
        .await?;
    // Admission precedes buffering. The detached worker owns capacity, the live
    // machine guard and the transaction even if its HTTP requester disappears.
    let receipt = admission::run(permit, async move {
        let _session = app.live.as_ref().map(|live| live.open(&identity));
        if !app.nodes.authorized(&identity) {
            return Err(AppError::credential_revoked(
                "machine authorization changed before ingestion",
            ));
        }
        let body = tokio::time::timeout(
            std::time::Duration::from_mins(30),
            axum::body::to_bytes(request.into_body(), MAX_COMMAND_BYTES + 4096),
        )
        .instrument(tracing::info_span!("ingestion_receive_body"))
        .await
        .map_err(|_| AppError::usage("ingestion upload timed out"))?
        .map_err(|_| {
            AppError::usage("ingestion request exceeds its body limit or could not be read")
        })?;
        let decode = tracing::info_span!("ingestion_decode_body", bytes = body.len());
        let upload: Upload = mash_search::blocking(move || {
            let upload: Upload = serde_json::from_slice(&body)
                .map_err(|_| AppError::usage("invalid canonical ingestion request"))?;
            upload.validate()?;
            Ok(upload)
        })
        .instrument(decode)
        .await?;
        if !app.nodes.authorized(&identity) {
            return Err(AppError::credential_revoked(
                "machine authorization changed before ingestion",
            ));
        }
        progress.phase(Phase::ApplyingHistory, Unit::Records);
        let receipt = app.store.ingest(&identity, &upload).boxed().await?;
        app.topic_changes.notify_one();
        Ok(receipt)
    })
    .await?;
    Ok(Json(receipt))
}
