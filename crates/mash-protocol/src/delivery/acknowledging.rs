//! Commit a request's verified receipts as one durable change to the queue.
use super::{Boundary, Job, Queue, base, job, source_key, store};
use mash_ingest::ingestion::{Command, Outcome, Receipt, Source, Upload};
use mash_model::AppError;
use rusqlite::{Transaction, TransactionBehavior, params};

impl Queue {
    pub fn acknowledge(&mut self, receipt: &Receipt) -> Result<(), AppError> {
        if receipt.sequence == self.delivery.acknowledged
            && receipt.instance == self.delivery.instance
            && receipt.digest == self.delivery.last_digest
            && receipt.history_revision == self.delivery.history_revision
            && receipt.outcome == self.delivery.last_outcome
        {
            return Ok(());
        }
        let upload = self
            .front()?
            .ok_or_else(|| AppError::usage("no upload awaits acknowledgement"))?;
        self.acknowledge_sent(&[upload], std::slice::from_ref(receipt))?;
        self.reclaim_if_drained()
    }

    /// `uploads` is the pending prefix previously read from this queue and
    /// sent without mutating it. Reuse those validated commands and commit
    /// all receipt effects before publishing any checkpoint to the caller.
    #[tracing::instrument(name = "delivery_acknowledge", skip_all, fields(commands = receipts.len()))]
    pub(crate) fn acknowledge_sent(
        &mut self,
        uploads: &[Upload],
        receipts: &[Receipt],
    ) -> Result<(), AppError> {
        if uploads.is_empty() || uploads.len() != receipts.len() {
            return Err(AppError::usage(
                "ingestion batch receipt count does not match",
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(AppError::database)?;
        let mut next = self.delivery.clone();
        let mut rejected_delta = None;
        for (upload, receipt) in uploads.iter().zip(receipts) {
            if next.acknowledged.checked_add(1) != Some(upload.sequence)
                || next.instance != upload.instance
            {
                return Err(AppError::usage("upload is no longer at the queue head"));
            }
            upload.verify_receipt(receipt)?;
            if receipt.history_revision < next.history_revision {
                return Err(AppError::usage(
                    "ingestion receipt moves history revision backwards",
                ));
            }
            let job = job(&transaction, receipt.sequence)?;
            let removed = transaction
                .execute(
                    "DELETE FROM commands WHERE sequence = ?1",
                    [store::signed(receipt.sequence)?],
                )
                .map_err(AppError::database)?;
            if removed != 1 {
                return Err(store::invalid());
            }
            if receipt.sequence == job.last
                && let Some(source) = finish_job(&transaction, job, upload, receipt)?
            {
                rejected_delta = Some(source);
            }
            next.acknowledged = receipt.sequence;
            next.history_revision = receipt.history_revision;
            next.last_digest.clone_from(&receipt.digest);
            next.last_outcome.clone_from(&receipt.outcome);
        }
        store::save_delivery(&transaction, &next)?;
        self.interrupt.at(Boundary::Acknowledging)?;
        tracing::info_span!("delivery_acknowledge_commit", commands = receipts.len())
            .in_scope(|| transaction.commit().map_err(AppError::database))?;
        self.delivery = next;
        if rejected_delta.is_some() {
            self.rejected_delta = rejected_delta;
        }
        self.interrupt.at(Boundary::Acknowledged)?;
        Ok(())
    }

    pub(super) fn reclaim_if_drained(&self) -> Result<(), AppError> {
        let empty: bool = self
            .connection
            .query_row("SELECT NOT EXISTS(SELECT 1 FROM commands)", [], |row| {
                row.get(0)
            })
            .map_err(AppError::database)?;
        if empty {
            store::reclaim(&self.connection)?;
        }
        Ok(())
    }
}

fn finish_job(
    transaction: &Transaction<'_>,
    job: Job,
    upload: &Upload,
    receipt: &Receipt,
) -> Result<Option<Source>, AppError> {
    transaction
        .execute(
            "DELETE FROM jobs WHERE first = ?1",
            [store::signed(job.first)?],
        )
        .map_err(AppError::database)?;
    let Some(checkpoint) = job.checkpoint else {
        return Ok(None);
    };
    let applied = receipt.outcome == Outcome::Applied;
    if applied {
        transaction
            .execute(
                "INSERT OR REPLACE INTO checkpoints VALUES (?1, ?2)",
                params![
                    source_key(&checkpoint.source),
                    store::json(&checkpoint.stamp)?
                ],
            )
            .map_err(AppError::database)?;
    }
    let source_commit = matches!(
        upload.command,
        Command::CommitSource { .. } | Command::RemoveSource { .. }
    );
    // Keep a base only when the service applied the source's final command.
    if source_commit {
        base::keep(
            transaction,
            &checkpoint.source,
            job.base.as_ref().filter(|_| applied),
        )?;
    }
    Ok((source_commit && job.delta && !applied).then_some(checkpoint.source))
}
