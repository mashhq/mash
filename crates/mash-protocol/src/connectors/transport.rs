//! Framed I/O for a running connector and exit diagnostics on broken pipes.
use super::{Process, STALL, exit_reason, platform_process, protocol_error, stalled};
use crate::AppError;
use mash_ingest::connector::{self, Event, Request};
use std::time::Duration;
use tokio::{io::AsyncWriteExt, time::timeout};

impl Process {
    pub(super) fn next_request(&mut self) -> Result<u64, AppError> {
        self.sequence = self.sequence.checked_add(1).ok_or_else(protocol_error)?;
        Ok(self.sequence)
    }

    pub(super) async fn send(&mut self, request: &Request) -> Result<(), AppError> {
        let prefix =
            connector::encode_payload(&mut self.buffer, request).map_err(|_| protocol_error())?;
        let result = timeout(STALL, async {
            self.input.write_all(&prefix).await?;
            self.input.write_all(&self.buffer).await?;
            self.input.flush().await
        })
        .await
        .map_err(|_| stalled())?;
        match result {
            Ok(()) => Ok(()),
            Err(error) => Err(self.pipe_error(error).await),
        }
    }

    pub(super) async fn receive(&mut self) -> Result<Event, AppError> {
        let output = self.output.as_mut().ok_or_else(protocol_error)?;
        let result = timeout(STALL, output.receive(&mut self.buffer))
            .await
            .map_err(|_| stalled())?;
        match result {
            Ok(event) => Ok(event),
            Err(error) => Err(self.pipe_error(error).await),
        }
    }

    async fn pipe_error(&mut self, error: std::io::Error) -> AppError {
        // A pipe can close just before the OS publishes the exit status.
        // Wait briefly so resource terminations appear in connector health.
        if matches!(
            error.kind(),
            std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::UnexpectedEof
        ) && let Ok(Ok(status)) = timeout(Duration::from_millis(100), self.child.wait()).await
            && !status.success()
        {
            return AppError::usage(exit_reason(&self.child, &self.mounts, status));
        }
        platform_process::resource_limit_reason(&self.child)
            .map_or_else(protocol_error, AppError::usage)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{ffi::OsString, path::Path};

    #[tokio::test]
    async fn a_connector_that_dies_from_its_cpu_limit_reports_the_reason() {
        let arguments = [OsString::from("-c"), OsString::from(r#"kill -XCPU "$$""#)];
        let Err(error) = Process::start(
            Path::new("/bin/sh"),
            &arguments,
            Vec::new(),
            false,
            None,
            mash_model::platform::connector::Mounts::default(),
        )
        .await
        else {
            panic!("a killed connector cannot complete its handshake");
        };
        assert_eq!(error.error.message, "connector exceeded its CPU time limit");
    }
}
