//! One request to the Mash Insights runtime: a local executable when one is
//! configured, otherwise the runtime the Mash server keeps beside itself. Both
//! take the same encoded request and give the same encoded answer.
use super::types::{ProcessRequest, ProcessResponse};
use crate::{AppError, config::ResolvedConfig};
use std::{path::Path, time::Duration};

pub(super) async fn invoke<T: serde::de::DeserializeOwned + Send + 'static>(
    configuration: &ResolvedConfig,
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
    let output = if let Some(executable) = &configuration.analytics.executable {
        local(
            executable,
            &super::reports::directory(configuration),
            input,
            timeout_ms,
        )
        .await?
    } else {
        // The server works for the same deadline plus its own start-up; its
        // saved reports are the group's, kept on the server.
        let server = crate::core::required_shared(configuration)?;
        crate::shared::client::analytics::runtime(server, input, timeout_ms.saturating_add(30_000))
            .await
            .map_err(|error| here(error, &server.api_url))?
    };
    let limit = Duration::from_millis(u64::from(timeout_ms));
    crate::blocking(move || answer(&output, Some(limit))).await
}

/// The result in one encoded answer, or the runtime's own error.
pub(super) fn decode<T: serde::de::DeserializeOwned>(output: &[u8]) -> Result<T, AppError> {
    answer(output, None)
}

/// The runtime stops work at the deadline it was given, `limit`, and says so
/// with the code `deadline`: that is the request's own time limit.
fn answer<T: serde::de::DeserializeOwned>(
    output: &[u8],
    limit: Option<Duration>,
) -> Result<T, AppError> {
    let response: ProcessResponse<T> = serde_json::from_slice(output)
        .map_err(|_| AppError::usage("Mash Insights returned an incompatible response"))?;
    match response {
        ProcessResponse::Success { ok: true, result } => Ok(result),
        ProcessResponse::Failure { ok: false, error } => match limit {
            Some(limit) if error.code == "deadline" => Err(AppError::query_timeout(limit)),
            _ => Err(AppError::usage(format!(
                "Mash Insights {}: {}",
                error.code, error.message
            ))),
        },
        _ => Err(AppError::usage(
            "Mash Insights returned an invalid success marker",
        )),
    }
}

/// A server without a runtime is the service on this computer more often
/// than not, and then one command installs it: say that instead of what to
/// do on whichever computer runs the server.
fn here(mut error: AppError, server: &str) -> AppError {
    use crate::core::stack;
    if error.error.message != crate::shared::client::analytics::NO_RUNTIME {
        return error;
    }
    let local = stack::Host::system()
        .ok()
        .filter(|host| stack::local_connection(host).is_some_and(|local| local.api_url == server));
    if let Some(said) = local.as_ref().and_then(stack::insights::missing) {
        error.error.message = said;
    }
    error
}

async fn local(
    executable: &Path,
    reports_directory: &Path,
    input: Vec<u8>,
    timeout_ms: u32,
) -> Result<Vec<u8>, AppError> {
    crate::platform::process::exchange_with_environment(
        executable,
        &[
            "--reports-dir".into(),
            reports_directory.as_os_str().to_owned(),
        ],
        input,
        Duration::from_millis(u64::from(timeout_ms) + 30_000),
        20 * 1024 * 1024,
        &[
            ("OPENBLAS_NUM_THREADS", "2"),
            ("OMP_NUM_THREADS", "2"),
            ("MKL_NUM_THREADS", "2"),
        ],
    )
    .await
    .map_err(|mut error| {
        error.error.message = format!("Mash Insights {}", error.error.message);
        if error.error.kind == crate::ErrorKind::Configuration {
            error.error.message.push_str(
                ". Check [analytics].executable, or remove it to use the Mash server's runtime.",
            );
        }
        error
    })
}
