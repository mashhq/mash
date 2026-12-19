//! Bounded canonical delivery with transactionally replayable receipts.
use super::{ApiError, App, Identity, admission};
use axum::{
    Json,
    extract::{Extension, Request, State},
};
use futures_util::FutureExt;
use mash_ingest::ingestion::{
    MAX_COMMAND_BYTES, MAX_UPLOAD_BATCH_BYTES, Receipt, Upload, UploadBatch,
};
use mash_model::AppError;
use mash_protocol::shared::activity::{Kind, Phase, Unit};
use tracing::Instrument as _;

pub(super) async fn receive(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<Receipt>, ApiError> {
    let receipt = receive_uploads(app, identity, request, false)
        .await?
        .pop()
        .ok_or_else(|| AppError::internal("missing ingestion receipt"))?;
    Ok(Json(receipt))
}

pub(super) async fn receive_batch(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    request: Request,
) -> Result<Json<Vec<Receipt>>, ApiError> {
    Ok(Json(receive_uploads(app, identity, request, true).await?))
}

async fn receive_uploads(
    app: App,
    identity: Identity,
    request: Request,
    grouped: bool,
) -> Result<Vec<Receipt>, AppError> {
    let progress = app
        .activity
        .start(&identity.group_id, &identity.node_id, Kind::Publication);
    let permit = admission::reserve(&app.uploads, &app.waiters, &progress)
        .instrument(tracing::info_span!("ingestion_admission"))
        .await?;
    // Admission precedes buffering. The detached worker owns capacity, the live
    // machine guard and the transaction even if its HTTP requester disappears.
    admission::run(permit, async move {
        let _session = app.live.as_ref().map(|live| live.open(&identity));
        if !app.nodes.authorized(&identity) {
            return Err(AppError::credential_revoked(
                "machine authorization changed before ingestion",
            ));
        }
        let body_limit = if grouped {
            MAX_UPLOAD_BATCH_BYTES
        } else {
            MAX_COMMAND_BYTES + 4096
        };
        let body = tokio::time::timeout(
            std::time::Duration::from_mins(30),
            axum::body::to_bytes(request.into_body(), body_limit),
        )
        .instrument(tracing::info_span!("ingestion_receive_body"))
        .await
        .map_err(|_| AppError::usage("ingestion upload timed out"))?
        .map_err(|_| {
            AppError::usage("ingestion request exceeds its body limit or could not be read")
        })?;
        let decode = tracing::info_span!("ingestion_decode_body", bytes = body.len());
        let uploads = mash_search::blocking(move || {
            let invalid = |_| AppError::usage("invalid canonical ingestion request");
            if grouped {
                let batch: UploadBatch = serde_json::from_slice(&body).map_err(invalid)?;
                batch.validate()?;
                Ok(batch.uploads)
            } else {
                let upload: Upload = serde_json::from_slice(&body).map_err(invalid)?;
                Ok(vec![upload])
            }
        })
        .instrument(decode)
        .await?;
        if !app.nodes.authorized(&identity) {
            return Err(AppError::credential_revoked(
                "machine authorization changed before ingestion",
            ));
        }
        progress.phase(Phase::ApplyingHistory, Unit::Records);
        let receipts = if grouped {
            app.store.ingest_batch(&identity, &uploads).boxed().await?
        } else {
            vec![app.store.ingest(&identity, &uploads[0]).boxed().await?]
        };
        app.topic_changes.notify_one();
        Ok(receipts)
    })
    .await
}
