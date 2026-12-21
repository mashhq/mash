//! A loopback worker with one resident Windows ML embedding session.
use super::{
    DIMENSIONS, MAX_BODY_BYTES, MAX_INPUT_BYTES, MAX_INPUTS, RECIPE, REQUEST_CONCURRENCY,
    REQUEST_ID_BYTES, REQUEST_MAGIC, RESPONSE_HEADER_BYTES, RESPONSE_MAGIC, VECTOR_BYTES,
};
use crate::{
    AppError,
    semantic::{EMBEDDING_REPOSITORY, models, windows_gpu},
};
use axum::{
    Router,
    body::{Bytes, to_bytes},
    extract::{Request, State},
    http::{StatusCode, header},
    routing::post,
};
use fastembed::TextEmbedding;
use std::{
    io::Read,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

const DEVICE_BATCH_SIZE: usize = 32;
const BODY_TIMEOUT: Duration = Duration::from_secs(15);

struct Worker {
    bearer: blake3::Hash,
    model: Mutex<TextEmbedding>,
    admissions: Arc<Semaphore>,
}

pub async fn serve(listen: SocketAddr, models: PathBuf, token_file: &Path) -> Result<(), AppError> {
    if !listen.ip().is_loopback() {
        return Err(AppError::usage(
            "the embedding worker requires a loopback address",
        ));
    }
    let token = std::fs::read_to_string(token_file).map_err(AppError::io)?;
    let token = token.trim();
    if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(AppError::configuration(
            "the embedding worker token must be 64 hexadecimal digits",
        ));
    }
    let (model, _lease) = crate::blocking(move || {
        let (assets, lease) = models::leased_assets(&models)?;
        let snapshot = models::snapshot(&assets, EMBEDDING_REPOSITORY)?;
        if snapshot.file_name().and_then(std::ffi::OsStr::to_str) != RECIPE.split(':').nth(1) {
            return Err(AppError::model(
                "the installed embedding model does not match the remote recipe",
            ));
        }
        let (model, engine) = windows_gpu::load(&assets)?;
        if engine != "windows-ml" {
            return Err(AppError::model("the embedding worker requires Windows ML"));
        }
        Ok((model, lease))
    })
    .await?;
    let worker = Arc::new(Worker {
        bearer: blake3::hash(format!("Bearer {token}").as_bytes()),
        model: Mutex::new(model),
        admissions: Arc::new(Semaphore::new(REQUEST_CONCURRENCY)),
    });
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .map_err(AppError::io)?;
    eprintln!("Mash embedding worker ready at http://{listen}/embed (Windows ML)");
    axum::serve(
        listener,
        Router::new()
            .route("/embed", post(embed))
            .with_state(worker),
    )
    .await
    .map_err(AppError::io)
}

async fn embed(
    State(worker): State<Arc<Worker>>,
    request: Request,
) -> Result<([(header::HeaderName, &'static str); 1], Bytes), StatusCode> {
    let supplied = request
        .headers()
        .get(header::AUTHORIZATION)
        .map_or(&[][..], header::HeaderValue::as_bytes);
    if blake3::hash(supplied) != worker.bearer {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let compressed = match request.headers().get(header::CONTENT_ENCODING) {
        None => false,
        Some(encoding) if encoding == "zstd" => true,
        Some(_) => return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE),
    };
    let admission = Arc::clone(&worker.admissions)
        .try_acquire_owned()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let body = tokio::time::timeout(BODY_TIMEOUT, to_bytes(request.into_body(), MAX_BODY_BYTES))
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let reply = tokio::task::spawn_blocking(move || {
        let _admission = admission;
        compute(&worker, &body, compressed)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    Ok((
        [(header::CONTENT_TYPE, "application/octet-stream")],
        Bytes::from(reply),
    ))
}

type RequestId = [u8; REQUEST_ID_BYTES];

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (value, rest) = bytes.split_at_checked(length)?;
    *bytes = rest;
    Some(value)
}

fn number(bytes: &mut &[u8]) -> Option<usize> {
    usize::try_from(u32::from_le_bytes(take(bytes, 4)?.try_into().ok()?)).ok()
}

fn decode(mut bytes: &[u8]) -> Option<(RequestId, Vec<&str>)> {
    if take(&mut bytes, 4)? != REQUEST_MAGIC {
        return None;
    }
    let recipe_length = usize::from(u16::from_le_bytes(take(&mut bytes, 2)?.try_into().ok()?));
    if take(&mut bytes, recipe_length)? != RECIPE.as_bytes() {
        return None;
    }
    let id = take(&mut bytes, REQUEST_ID_BYTES)?.try_into().ok()?;
    let count = number(&mut bytes)?;
    if !(1..=MAX_INPUTS).contains(&count) {
        return None;
    }
    let mut texts = vec![None; count];
    let mut size = 0;
    for _ in 0..count {
        let text = texts.get_mut(number(&mut bytes)?)?;
        if text.is_some() {
            return None;
        }
        let length = number(&mut bytes)?;
        size = length.checked_add(size)?;
        if size > MAX_INPUT_BYTES {
            return None;
        }
        *text = Some(std::str::from_utf8(take(&mut bytes, length)?).ok()?);
    }
    if !bytes.is_empty() {
        return None;
    }
    Some((id, texts.into_iter().collect::<Option<_>>()?))
}

fn compute(worker: &Worker, bytes: &[u8], compressed: bool) -> Result<Vec<u8>, StatusCode> {
    let invalid = StatusCode::BAD_REQUEST;
    let failed = StatusCode::INTERNAL_SERVER_ERROR;
    let mut decompressed = Vec::new();
    let frame = if compressed {
        let mut decoder = zstd::stream::read::Decoder::new(bytes).map_err(|_| invalid)?;
        // Bound the decoder window as well as its output.
        decoder.window_log_max(23).map_err(|_| invalid)?;
        decoder
            .take(MAX_BODY_BYTES as u64 + 1)
            .read_to_end(&mut decompressed)
            .map_err(|_| invalid)?;
        if decompressed.len() > MAX_BODY_BYTES {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        &decompressed
    } else {
        bytes
    };
    let (id, texts) = decode(frame).ok_or(invalid)?;
    let count = texts.len();
    let mut model = worker.model.lock().map_err(|_| failed)?;
    let start = Instant::now();
    let vectors = model
        .embed(texts, Some(DEVICE_BATCH_SIZE))
        .map_err(|_| failed)?;
    let milliseconds = u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX);
    drop(model);
    if vectors.len() != count {
        return Err(failed);
    }
    reply(id, milliseconds, vectors).ok_or(failed)
}

fn reply(id: RequestId, milliseconds: u32, vectors: Vec<Vec<f32>>) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(RESPONSE_HEADER_BYTES + VECTOR_BYTES * vectors.len());
    bytes.extend_from_slice(RESPONSE_MAGIC);
    bytes.extend_from_slice(&id);
    bytes.extend_from_slice(&milliseconds.to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(vectors.len()).ok()?.to_le_bytes());
    for (index, vector) in vectors.into_iter().enumerate() {
        if vector.len() != DIMENSIONS || !vector.iter().all(|value| value.is_finite()) {
            return None;
        }
        bytes.extend_from_slice(&u32::try_from(index).ok()?.to_le_bytes());
        for value in vector {
            bytes.extend_from_slice(&(value as f16).to_bits().to_le_bytes());
        }
    }
    Some(bytes)
}

#[cfg(test)]
#[test]
fn worker_frames_round_trip_through_the_client() {
    let batch = super::request(&["exact meal", "pine table"]).unwrap();
    let mut frame = super::encode(&batch).unwrap();
    let (id, texts) = decode(&frame).unwrap();
    assert_eq!(texts, ["exact meal", "pine table"]);
    assert_eq!(&id, batch.request_id.as_bytes());
    let mut vector = vec![0.0; DIMENSIONS];
    vector[0] = 1.0;
    let response = reply(id, 17, vec![vector; 2]).unwrap();
    let result = super::validate(&response, &batch).unwrap();
    assert_eq!(result.inference_milliseconds, 17);
    assert_eq!(result.vectors.len(), 2);
    frame.push(0);
    assert!(decode(&frame).is_none());
}
