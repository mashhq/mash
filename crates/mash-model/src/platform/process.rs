//! Bounded request/response exchanges with an explicitly selected executable.
use crate::AppError;
use std::{ffi::OsString, path::Path, process::Stdio, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt};

/// Internal workers use the currently running Mash executable and its installed code.
pub fn current_executable() -> Result<std::path::PathBuf, AppError> {
    std::env::current_exe().map_err(AppError::io)
}

/// Start a Windows process that keeps running after the caller exits.
#[cfg(windows)]
pub fn start_background(
    executable: &Path,
    arguments: &[OsString],
    log: &Path,
) -> Result<(), AppError> {
    use std::os::windows::process::CommandExt;

    let output = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(AppError::io)?;
    std::process::Command::new(executable)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(AppError::io)?)
        .stderr(output)
        // CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW.
        // A console-less child can still belong to a Windows OpenSSH session's
        // job. The WSL invocation must outlive that job to keep the guest up.
        .creation_flags(0x0000_0200 | 0x0100_0000 | 0x0800_0000)
        .spawn()
        .map_err(|error| {
            AppError::configuration(format!(
                "The background process could not detach from this Windows session ({error}). Try a regular Windows terminal."
            ))
        })?;
    Ok(())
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

/// Run a bounded helper from a synchronous model-loading worker.
#[cfg(all(windows, target_arch = "x86_64", target_env = "msvc"))]
pub fn exchange_blocking(
    executable: &Path,
    arguments: &[OsString],
    timeout: Duration,
    max_output: u64,
) -> Result<Vec<u8>, AppError> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(AppError::io)?;
                runtime.block_on(exchange(
                    executable,
                    arguments,
                    Vec::new(),
                    timeout,
                    max_output,
                ))
            })
            .join()
            .map_err(|_| AppError::internal("helper process worker panicked"))?
    })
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
        let ((), output, (), status) =
            tokio::try_join!(write, read(stdout, max_output), discard(stderr), wait)?;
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

/// How a program run with [`run`] ended.
pub struct Completed {
    pub success: bool,
    /// Its standard output, bounded.
    pub output: Vec<u8>,
}

/// Run a program to its end in `directory` and say whether it succeeded,
/// without treating failure as an error: the caller decides what a failure
/// means. Its standard output is collected up to 1 MiB. With `visible` its
/// standard error is this process's own, so a long download shows its
/// progress; otherwise it is discarded. A timeout or a dropped future stops
/// the program. No shell is used.
pub async fn run(
    executable: &Path,
    arguments: &[OsString],
    directory: &Path,
    visible: bool,
    timeout: Duration,
) -> Result<Completed, AppError> {
    let mut child = tokio::process::Command::new(executable)
        .args(arguments)
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if visible {
            Stdio::inherit()
        } else {
            Stdio::null()
        })
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| AppError::configuration(format!("program could not start: {error}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::internal("program stdout unavailable"))?;
    let finish = async {
        let (output, status) = tokio::try_join!(read(stdout, 1024 * 1024), async {
            child.wait().await.map_err(AppError::io)
        })?;
        Ok(Completed {
            success: status.success(),
            output,
        })
    };
    tokio::time::timeout(timeout, finish)
        .await
        .map_err(|_| AppError::usage("program exceeded its time budget"))?
}

/// The most of a watched program's standard error that is read.
const WATCHED: u64 = 64 * 1024 * 1024;

/// Run a program to its end like [`run`], following its standard error:
/// `event` gets each line as it arrives, and `None` about once a second in
/// between, so a caller showing progress can keep a clock moving. Lines that
/// are not UTF-8 are passed with the bad bytes replaced.
pub async fn watch(
    executable: &Path,
    arguments: &[OsString],
    directory: &Path,
    timeout: Duration,
    event: impl FnMut(Option<&str>) + Send,
) -> Result<Completed, AppError> {
    let mut child = tokio::process::Command::new(executable)
        .args(arguments)
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| AppError::configuration(format!("program could not start: {error}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::internal("program stdout unavailable"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| AppError::internal("program stderr unavailable"))?;
    let event = std::sync::Mutex::new(event);
    let tell = |line: Option<&str>| {
        if let Ok(mut event) = event.lock() {
            event(line);
        }
    };
    let follow = async {
        let mut lines = tokio::io::BufReader::new(stderr.take(WATCHED));
        let mut line = Vec::new();
        loop {
            line.clear();
            if lines
                .read_until(b'\n', &mut line)
                .await
                .map_err(AppError::io)?
                == 0
            {
                return Ok(());
            }
            tell(Some(String::from_utf8_lossy(&line).trim_end()));
        }
    };
    let finish = async {
        let (output, (), status) = tokio::try_join!(read(stdout, 1024 * 1024), follow, async {
            child.wait().await.map_err(AppError::io)
        })?;
        Ok(Completed {
            success: status.success(),
            output,
        })
    };
    let clock = async {
        let mut ticks = tokio::time::interval(Duration::from_secs(1));
        ticks.tick().await;
        loop {
            ticks.tick().await;
            tell(None);
        }
    };
    tokio::time::timeout(timeout, async {
        tokio::select! {
            finished = finish => finished,
            () = clock => Err(AppError::internal("program clock stopped")),
        }
    })
    .await
    .map_err(|_| AppError::usage("program exceeded its time budget"))?
}

/// Drain a child's standard error without keeping it. It is diagnostic and
/// never part of the answer, and its size says nothing about the answer's:
/// a dashboard run with `MASH_TRACE=1` passes that on to the embedding child,
/// whose traces for one month's chats are half a megabyte. It is read to the
/// end only so the child never blocks on a full pipe; the deadline bounds it.
async fn discard(stream: impl AsyncRead + Unpin) -> Result<(), AppError> {
    let mut stream = stream;
    tokio::io::copy(&mut stream, &mut tokio::io::sink())
        .await
        .map_err(AppError::io)?;
    Ok(())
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
