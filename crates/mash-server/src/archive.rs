//! Bounded streaming of canonical archives through the authenticated service.
use super::{ApiError, App, Identity, admission};
use axum::{
    Json,
    body::{Body, Bytes},
    extract::{Extension, Query, Request, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use futures_util::{FutureExt, StreamExt, stream};
use mash_model::AppError;
use mash_protocol::shared::{activity, protocol::archive};
use std::{io, sync::Arc, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const DEADLINE: Duration = Duration::from_secs(archive::DEADLINE_SECONDS);
const MANIFEST_HEADER: &str = "x-mash-archive-manifest";
static EXPORTS: std::sync::LazyLock<Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| Arc::new(tokio::sync::Semaphore::new(2)));

pub(super) async fn export(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
) -> Result<Response, ApiError> {
    let deadline = tokio::time::Instant::now() + DEADLINE;
    let permit = EXPORTS
        .clone()
        .try_acquire_owned()
        .map_err(|_| AppError::shared("archive export capacity is busy"))?;
    let directory = mash_search::blocking(workspace).await?;
    let path = directory.path().join("history.jsonl");
    let manifest = tokio::time::timeout_at(deadline, app.store.export_archive(&identity, &path))
        .await
        .map_err(|_| AppError::shared("archive export timed out"))??;
    let manifest_header = HeaderValue::from_str(
        &serde_json::to_string(&manifest)
            .map_err(|_| AppError::internal("invalid archive manifest"))?,
    )
    .map_err(|_| AppError::internal("invalid archive manifest header"))?;
    let mut file = tokio::fs::File::open(&path)
        .await
        .map_err(|_| AppError::internal("could not read exported archive"))?;
    let (sender, receiver) = tokio::sync::mpsc::channel::<Result<Bytes, io::Error>>(2);
    // The producer owns its private spool and capacity. Disconnects and slow
    // consumers release both within the transfer deadline.
    tokio::spawn(async move {
        let _directory = directory;
        let _permit = permit;
        let transfer = async {
            let mut buffer = vec![0; 64 * 1024];
            loop {
                match file.read(&mut buffer).await {
                    Ok(0) => break,
                    Ok(bytes) => {
                        if sender
                            .send(Ok(Bytes::copy_from_slice(&buffer[..bytes])))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(_) => {
                        let _ = sender
                            .send(Err(io::Error::other("archive read failed")))
                            .await;
                        break;
                    }
                }
            }
        };
        let _ = tokio::time::timeout_at(deadline, transfer).await;
    });
    let stream = stream::unfold(receiver, |mut receiver| async {
        receiver.recv().await.map(|chunk| (chunk, receiver))
    });
    let mut response = Body::from_stream(stream.fuse()).into_response();
    response
        .headers_mut()
        .insert(MANIFEST_HEADER, manifest_header);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-ndjson"),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

pub(super) async fn import(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Query(input): Query<archive::Import>,
    request: Request,
) -> Result<Json<archive::Receipt>, ApiError> {
    input.validate()?;
    let progress = app.activity.start(
        &identity.group_id,
        &identity.node_id,
        activity::Kind::Publication,
    );
    let permit = admission::reserve(&app.uploads, &app.waiters, &progress).await?;
    let receipt = admission::run(permit, async move {
        let _session = app.live.as_ref().map(|live| live.open(&identity));
        tokio::time::timeout(DEADLINE, async {
            let directory = mash_search::blocking(workspace).await?;
            let path = directory.path().join("history.jsonl");
            receive(request.into_body(), &path, &input.digest).await?;
            if !app.nodes.authorized(&identity) {
                return Err(AppError::credential_revoked(
                    "machine authorization changed before archive import",
                ));
            }
            progress.phase(activity::Phase::ApplyingHistory, activity::Unit::Records);
            app.store
                .import_archive(&identity, &input, &path)
                .boxed()
                .await
        })
        .await
        .map_err(|_| {
            AppError::shared(
                "archive import timed out; retry the same archive to resolve its receipt",
            )
        })?
    })
    .await?;
    Ok(Json(receipt))
}

async fn receive(body: Body, path: &std::path::Path, expected: &str) -> Result<(), AppError> {
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .await
        .map_err(|_| AppError::internal("could not create archive upload"))?;
    let mut stream = body.into_data_stream();
    let mut digest = blake3::Hasher::new();
    let mut bytes = 0_u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| AppError::usage("archive upload could not be read"))?;
        bytes = bytes.saturating_add(chunk.len() as u64);
        if bytes > archive::MAX_ARCHIVE_BYTES {
            return Err(AppError::usage("archive exceeds the supported size limit"));
        }
        digest.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|_| AppError::internal("could not save archive upload"))?;
    }
    file.flush()
        .await
        .map_err(|_| AppError::internal("could not finish archive upload"))?;
    if digest.finalize().to_hex().as_str() != expected {
        return Err(AppError::usage(
            "archive digest does not match the import request",
        ));
    }
    Ok(())
}

fn workspace() -> Result<tempfile::TempDir, AppError> {
    let mut builder = tempfile::Builder::new();
    mash_model::platform::private_tempdir(&mut builder);
    builder
        .tempdir()
        .map_err(|_| AppError::internal("could not create archive workspace"))
}
