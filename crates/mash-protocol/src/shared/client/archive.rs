//! Stream canonical archives with bounded bodies and verified content digests.
use super::{ADMISSION, Endpoint, request};
use crate::{AppError, config::SharedConfig, shared::protocol::archive};
use reqwest::Method;
use std::path::Path;
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;

pub fn validate_manifest(manifest: &archive::Manifest) -> Result<(), AppError> {
    if !(1..=archive::FORMAT_VERSION).contains(&manifest.format_version)
        || manifest.bytes == 0
        || manifest.bytes > archive::MAX_ARCHIVE_BYTES
    {
        return Err(AppError::usage("unsupported archive format or size"));
    }
    import_request(manifest).validate()
}

fn import_request(manifest: &archive::Manifest) -> archive::Import {
    archive::Import {
        operation_id: format!("archive-{}", manifest.digest),
        digest: manifest.digest.clone(),
    }
}

pub async fn download(config: &SharedConfig, path: &Path) -> Result<archive::Manifest, AppError> {
    tokio::time::timeout(Endpoint::Archive.timeout(), download_inner(config, path))
        .await
        .map_err(|_| AppError::shared("archive download timed out"))?
}

async fn download_inner(config: &SharedConfig, path: &Path) -> Result<archive::Manifest, AppError> {
    let _permit = ADMISSION
        .bulk
        .acquire()
        .await
        .map_err(|_| AppError::shared("archive transport admission is unavailable"))?;
    let mut response = request(config, Method::GET, Endpoint::Archive)?
        .send()
        .await
        .map_err(|_| AppError::shared("could not download archive from the Mash service"))?;
    super::window::check(&response)?;
    if !response.status().is_success() {
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(super::unauthorized_answer(response).await);
        }
        return Err(rejection(response).await);
    }
    let manifest: archive::Manifest = response
        .headers()
        .get("x-mash-archive-manifest")
        .filter(|header| header.as_bytes().len() <= 4096)
        .and_then(|header| serde_json::from_slice(header.as_bytes()).ok())
        .ok_or_else(|| AppError::shared("archive response is missing a valid manifest"))?;
    validate_manifest(&manifest)?;
    let path = path.to_owned();
    let parent = path
        .parent()
        .ok_or_else(|| AppError::usage("archive output needs a parent directory"))?
        .to_owned();
    let temporary = crate::blocking(move || {
        tempfile::NamedTempFile::new_in(parent)
            .map_err(|_| AppError::internal("could not create private archive file"))
    })
    .await?;
    let handle = temporary
        .reopen()
        .map_err(|_| AppError::internal("could not open private archive file"))?;
    let mut file = tokio::fs::File::from_std(handle);
    let mut digest = blake3::Hasher::new();
    let mut bytes = 0_u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| AppError::shared("archive download was interrupted"))?
    {
        bytes = bytes.saturating_add(chunk.len() as u64);
        if bytes > manifest.bytes {
            return Err(AppError::shared("archive exceeds its declared size"));
        }
        digest.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|_| AppError::internal("could not save archive"))?;
    }
    if bytes != manifest.bytes || digest.finalize().to_hex().as_str() != manifest.digest {
        return Err(AppError::shared(
            "archive download failed its integrity check",
        ));
    }
    file.sync_all()
        .await
        .map_err(|_| AppError::internal("could not flush archive to disk"))?;
    drop(file);
    crate::blocking(move || {
        temporary.persist_noclobber(path).map(|_| ()).map_err(|_| {
            AppError::usage("could not save archive without overwriting an existing file")
        })
    })
    .await?;
    Ok(manifest)
}


/// What the service said when it rejected the download, when it said
/// anything readable. The archive endpoints answer failures with the
/// error body; the reason (a full archive, a busy exporter) is the
/// difference between a retry and a report, so it travels with the
/// status instead of being dropped.
async fn rejection(mut response: reqwest::Response) -> AppError {
    let status = response.status().as_u16();
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        body.extend_from_slice(&chunk);
        if body.len() > 4096 {
            break;
        }
    }
    match server_message(&body) {
        Some(message) => AppError::shared(format!(
            "archive download rejected (HTTP {status}): {message}"
        )),
        None => AppError::shared(format!("archive download rejected (HTTP {status})")),
    }
}

fn server_message(body: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let message = value.get("error")?.get("message")?.as_str()?;
    (!message.is_empty() && message.len() <= 512).then(|| message.to_owned())
}

pub async fn upload(
    config: &SharedConfig,
    path: &Path,
    manifest: &archive::Manifest,
) -> Result<archive::Receipt, AppError> {
    validate_manifest(manifest)?;
    let input = import_request(manifest);
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|_| AppError::usage("could not open archive file"))?;
    let metadata = file
        .metadata()
        .await
        .map_err(|_| AppError::usage("could not inspect archive file"))?;
    if !metadata.is_file() || metadata.len() != manifest.bytes {
        return Err(AppError::usage(
            "archive file does not match its manifest size",
        ));
    }
    // This streamed mutation is sent once. A later explicit retry carries the
    // same operation ID and digest, resolving the service's durable receipt.
    let receipt: archive::Receipt = super::response(
        request(config, Method::POST, Endpoint::ArchiveImport)?
            .query(&input)
            .header(reqwest::header::CONTENT_TYPE, "application/x-ndjson")
            .body(reqwest::Body::wrap_stream(ReaderStream::new(file))),
        Endpoint::ArchiveImport,
    )
    .await?;
    if receipt.operation_id != input.operation_id
        || receipt.digest != input.digest
        || receipt.chats != manifest.chats
        || receipt.messages != manifest.messages
        || receipt.revision < 0
    {
        return Err(AppError::shared(
            "archive import returned an inconsistent receipt",
        ));
    }
    crate::shared::validation::valid_id(&receipt.instance)?;
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::server_message;

    #[test]
    fn server_message_reads_the_error_body() {
        let body = br#"{"error":{"kind":"usage","message":"invalid history archive: archive exceeds the total archive size limit","retryable":false}}"#;
        assert_eq!(
            server_message(body).as_deref(),
            Some("invalid history archive: archive exceeds the total archive size limit")
        );
    }

    #[test]
    fn server_message_ignores_anything_else() {
        assert_eq!(server_message(b"not json"), None);
        assert_eq!(server_message(br#"{"error":{}}"#), None);
        assert_eq!(server_message(br#"{"error":{"message":""}}"#), None);
    }
}
