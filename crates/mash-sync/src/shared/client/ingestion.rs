//! Single-attempt authenticated delivery of immutable, durably queued commands.
use super::{Endpoint, post};
use crate::{AppError, config::SharedConfig, delivery::Queue};
use mash_silver::ingestion::{Receipt, Upload};

pub async fn upload(config: &SharedConfig, upload: &Upload) -> Result<Receipt, AppError> {
    upload.validate()?;
    let receipt: Receipt = post(config, Endpoint::Ingestion, upload).await?;
    upload.verify_receipt(&receipt)?;
    Ok(receipt)
}

/// Stop on an unknown outcome. Reopening the queue resends the exact command,
/// which the service resolves from its transactionally persisted receipt.
pub async fn drain(config: &SharedConfig, mut queue: Queue) -> Result<Queue, AppError> {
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
        let receipt = upload(config, &pending).await?;
        queue = crate::blocking(move || {
            queue.acknowledge(&receipt)?;
            Ok(queue)
        })
        .await?;
    }
}

#[cfg(test)]
mod tests;
