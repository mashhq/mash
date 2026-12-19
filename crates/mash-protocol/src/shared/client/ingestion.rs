//! Single-attempt authenticated delivery of immutable, durably queued commands.
use super::{Endpoint, post};
use crate::{AppError, config::SharedConfig, delivery::Queue};
use mash_ingest::ingestion::{Receipt, Upload};
use std::time::Duration;

#[tracing::instrument(name = "ingestion_upload", skip_all)]
pub async fn upload(config: &SharedConfig, upload: &Upload) -> Result<Receipt, AppError> {
    upload.validate()?;
    let receipt: Receipt = post(config, Endpoint::Ingestion, upload).await?;
    upload.verify_receipt(&receipt)?;
    Ok(receipt)
}

/// How long the front upload waits for a busy service to admit it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Patience {
    /// The pause after the first busy answer; each further one doubles it.
    pub(crate) first: Duration,
    pub(crate) longest: Duration,
    /// The pass fails once waiting would pass this.
    pub(crate) total: Duration,
}

impl Patience {
    /// A long reread meets a service busy with other machines' uploads or a
    /// short-lived lock; it outlasts that and fails on anything longer.
    pub(crate) const INDEX: Self = Self {
        first: Duration::from_secs(1),
        longest: Duration::from_secs(30),
        total: Duration::from_mins(30),
    };
    #[cfg(test)]
    pub(crate) const NONE: Self = Self {
        first: Duration::ZERO,
        longest: Duration::ZERO,
        total: Duration::ZERO,
    };
}

/// Send the front command, waiting while the service answers that it is busy
/// (its own retryable 503: its mutation capacity or wait queue is full, or a
/// database connection was not free in time). A bare 503, such as a proxy's
/// for a service that is down, ends the pass as before. Resending is safe because the command
/// is immutable and durably queued, and the service commits each command's
/// effect, delivery sequence and digest-bound receipt in one transaction:
/// either nothing was committed and the resend applies it once, or it was
/// and the resend gets the stored receipt without writing again. The same
/// holds when a busy answer hides a commit whose response was lost. Other
/// failures end the pass, as before, and the next `mash index` resends.
async fn upload_patiently(
    config: &SharedConfig,
    pending: &Upload,
    patience: Patience,
) -> Result<Receipt, AppError> {
    let started = std::time::Instant::now();
    let mut pause = patience.first;
    let mut waited = false;
    loop {
        match upload(config, pending).await {
            Err(error) if super::busy(&error) && started.elapsed() + pause <= patience.total => {
                waited = true;
                tracing::info!(
                    waited_ms = crate::progress::milliseconds(started),
                    pause_ms = pause.as_millis(),
                    "Mash service is busy; waiting to resend the upload"
                );
                crate::progress::emit(&crate::progress::Event::new(
                    crate::progress::Phase::SharedWaiting,
                    crate::progress::milliseconds(started),
                    None,
                ));
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(patience.longest);
            }
            Err(mut error) if waited && super::busy(&error) => {
                error.error.message = format!(
                    "{} (waited {} s for the service to admit this upload; run `mash index` again to resume where it stopped)",
                    error.error.message,
                    started.elapsed().as_secs()
                );
                return Err(error);
            }
            other => return other,
        }
    }
}

/// Stop on an unknown outcome. Reopening the queue resends the exact command,
/// which the service resolves from its transactionally persisted receipt.
pub async fn drain(config: &SharedConfig, queue: Queue) -> Result<Queue, AppError> {
    drain_with(config, queue, Patience::INDEX).await
}

#[tracing::instrument(name = "ingestion_drain", skip_all)]
pub(crate) async fn drain_with(
    config: &SharedConfig,
    mut queue: Queue,
    patience: Patience,
) -> Result<Queue, AppError> {
    loop {
        let (returned, pending) = crate::blocking(move || {
            let pending = queue.front()?;
            Ok((queue, pending))
        })
        .await?;
        queue = returned;
        let Some(pending) = pending else {
            return Ok(queue);
        };
        let receipt = upload_patiently(config, &pending, patience).await?;
        let outcome = receipt.outcome.clone();
        queue = crate::blocking(move || {
            queue.acknowledge(&receipt)?;
            Ok(queue)
        })
        .await?;
        // A rejected delta is answered with the whole source by the pass
        // that read it, not reported as a rejected source.
        if let mash_ingest::ingestion::Outcome::Rejected { message } = outcome
            && !queue.has_rejected_delta()
        {
            return Err(AppError::configuration(format!(
                "Mash retained the previous history after rejecting this source. {message}. Repair the source and run mash index again."
            )));
        }
    }
}

#[cfg(test)]
mod tests;
