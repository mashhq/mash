use super::types::{ProcessRequest, ProcessResponse};
use crate::AppError;
use std::{path::Path, time::Duration};

pub(super) async fn invoke<T: serde::de::DeserializeOwned + Send + 'static>(
    executable: &Path,
    reports_directory: &Path,
    request: ProcessRequest,
    timeout_ms: u32,
) -> Result<T, AppError> {
    let input = crate::blocking(move || {
        let encoded = serde_json::to_vec(&request).map_err(|error| {
            AppError::usage(format!("analytics input could not be encoded: {error}"))
        })?;
        if encoded.len() > 257 * 1024 * 1024 {
            return Err(AppError::usage("analytics request exceeds its byte limit"));
        }
        Ok(encoded)
    })
    .await?;
    let output = crate::platform::process::exchange_with_environment(
        executable,
        &["--reports-dir".into(), reports_directory.as_os_str().to_owned()],
        input,
        Duration::from_millis(u64::from(timeout_ms) + 30_000),
        20 * 1024 * 1024,
        &[("OPENBLAS_NUM_THREADS", "2"), ("OMP_NUM_THREADS", "2"), ("MKL_NUM_THREADS", "2")],
    ).await.map_err(|mut error| {
        error.error.message = format!("Mash Insights {}", error.error.message);
        if error.error.kind == crate::ErrorKind::Configuration {
            error.error.message.push_str(". Install the optional Mash Insights package and configure [analytics].executable if it is outside PATH.");
        }
        error
    })?;
    crate::blocking(move || {
        let response: ProcessResponse<T> = serde_json::from_slice(&output)
            .map_err(|_| AppError::usage("Mash Insights returned an incompatible response"))?;
        match response {
            ProcessResponse::Success { ok: true, result } => Ok(result),
            ProcessResponse::Failure { ok: false, error } => Err(AppError::usage(format!(
                "Mash Insights {}: {}",
                error.code, error.message
            ))),
            _ => Err(AppError::usage(
                "Mash Insights returned an invalid success marker",
            )),
        }
    })
    .await
}
