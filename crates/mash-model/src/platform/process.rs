//! Bounded request/response exchanges with an explicitly selected executable.
use crate::AppError;
use std::{ffi::OsString, path::Path, process::Stdio, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

/// Internal workers use the currently running Mash executable and its installed code.
pub fn current_executable() -> Result<std::path::PathBuf, AppError> {
    std::env::current_exe().map_err(AppError::io)
}

/// Send one input and close stdin, then collect one bounded output. A timeout,
/// rejected output, or dropped future terminates the child. No shell is used.
pub async fn exchange(
    executable: &Path,
    arguments: &[OsString],
    input: Vec<u8>,
    timeout: Duration,
    max_output: u64,
) -> Result<Vec<u8>, AppError> {
    exchange_with_environment(executable, arguments, input, timeout, max_output, &[]).await
}

/// A bounded worker exchange with explicit execution settings for this child only.
pub async fn exchange_with_environment(
    executable: &Path,
    arguments: &[OsString],
    input: Vec<u8>,
    timeout: Duration,
    max_output: u64,
    environment: &[(&str, &str)],
) -> Result<Vec<u8>, AppError> {
    let mut child = tokio::process::Command::new(executable)
        .args(arguments)
        .envs(environment.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| AppError::configuration(format!("runtime could not start: {error}")))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| AppError::internal("runtime stdin unavailable"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::internal("runtime stdout unavailable"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| AppError::internal("runtime stderr unavailable"))?;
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
            read(stdout, max_output),
            read(stderr, 64 * 1024),
            wait
        )?;
        if !status.success() {
            return Err(AppError::usage(
                "runtime process did not complete successfully",
            ));
        }
        Ok(output)
    };
    tokio::time::timeout(timeout, communicate)
        .await
        .map_err(|_| AppError::usage("runtime process exceeded its time budget"))?
}

async fn read(stream: impl AsyncRead + Unpin, limit: u64) -> Result<Vec<u8>, AppError> {
    let mut output = Vec::new();
    stream
        .take(limit.saturating_add(1))
        .read_to_end(&mut output)
        .await
        .map_err(AppError::io)?;
    if output.len() as u64 > limit {
        return Err(AppError::usage(
            "runtime process output exceeded its byte limit",
        ));
    }
    Ok(output)
}

#[cfg(test)]
mod tests;
