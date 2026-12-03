use super::types::{ProcessRequest, ProcessResponse};
use crate::AppError;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

const MAX_OUTPUT: u64 = 20 * 1024 * 1024;

pub(super) async fn invoke<T: serde::de::DeserializeOwned>(
    executable: &Path,
    reports_directory: &Path,
    request: ProcessRequest,
    timeout_ms: u32,
) -> Result<T, AppError> {
    let input = crate::blocking(move || {
        serde_json::to_vec(&request).map_err(|error| {
            AppError::usage(format!("analytics input could not be encoded: {error}"))
        })
    })
    .await?;
    let mut child = tokio::process::Command::new(executable)
        .arg("--reports-dir").arg(reports_directory)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .kill_on_drop(true).spawn().map_err(|error| AppError::configuration(format!("Mashlytics could not start: {error}. Install the optional Mashlytics package and configure [analytics].executable if it is outside PATH.")))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| AppError::internal("analytics stdin unavailable"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::internal("analytics stdout unavailable"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| AppError::internal("analytics stderr unavailable"))?;
    let communicate = async {
        let write = async {
            stdin.write_all(&input).await.map_err(AppError::io)?;
            stdin.shutdown().await.map_err(AppError::io)?;
            drop(stdin);
            Ok(())
        };
        let wait = async { child.wait().await.map_err(AppError::io) };
        let ((), output, _, status) = tokio::try_join!(
            write,
            read(stdout, MAX_OUTPUT),
            read(stderr, 64 * 1024),
            wait
        )?;
        if !status.success() {
            return Err(AppError::usage(
                "Mashlytics failed; its process did not complete successfully",
            ));
        }
        let response: ProcessResponse<T> = serde_json::from_slice(&output)
            .map_err(|_| AppError::usage("Mashlytics returned an incompatible response"))?;
        match response {
            ProcessResponse::Success { ok: true, result } => Ok(result),
            ProcessResponse::Failure { ok: false, error } => Err(AppError::usage(format!(
                "Mashlytics {}: {}",
                error.code, error.message
            ))),
            _ => Err(AppError::usage(
                "Mashlytics returned an invalid success marker",
            )),
        }
    };
    tokio::time::timeout(
        Duration::from_millis(u64::from(timeout_ms) + 30_000),
        communicate,
    )
    .await
    .map_err(|_| AppError::usage("analytics query exceeded its time budget"))?
}

async fn read(stream: impl AsyncRead + Unpin, limit: u64) -> Result<Vec<u8>, AppError> {
    let mut output = Vec::new();
    stream
        .take(limit + 1)
        .read_to_end(&mut output)
        .await
        .map_err(AppError::io)?;
    if output.len() as u64 > limit {
        return Err(AppError::usage(
            "Mashlytics process output exceeded its byte limit",
        ));
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn analytics_process_output_is_bounded() {
        assert_eq!(super::read(&b"abc"[..], 3).await.unwrap(), b"abc");
        let error = super::read(&b"abcd"[..], 3).await.unwrap_err();
        assert!(error.error.message.contains("byte limit"));
    }
}
