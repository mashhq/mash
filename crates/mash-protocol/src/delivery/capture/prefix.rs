//! Re-read the current source to find the portion the service already holds.
use super::{Queue, Reading, prepare};
use crate::{
    AppError,
    delivery::reading::{Prepared, read_digest},
};
use mash_ingest::{
    ingestion::{Source, chain::Chain},
    messages::Messages,
};
use std::{ops::Range, thread};

const MAX_WORKERS: usize = 8;
const ROWS_PER_WORKER: usize = 1024;

type Digests = (String, String);

#[cfg(test)]
mod tests;

/// Prepare independent message ranges concurrently and fold them in source
/// order. The service still checks the same acknowledged prefix.
#[tracing::instrument(name = "delivery_compare_source_prefix", skip_all, fields(messages = messages.len()))]
pub(super) fn chain(
    queue: &Queue,
    source: &Source,
    messages: &Messages,
    attempt: &str,
    reading: &Reading,
) -> Result<Vec<Chain>, AppError> {
    let prepared = tracing::info_span!("delivery_load_prepared")
        .in_scope(|| queue.prepared(source, &reading.recipe));
    let prefix = Prefix {
        messages,
        prepared: &prepared,
        attempt,
        reading,
    };
    let count = messages.len();
    let workers = if count >= 2 * ROWS_PER_WORKER {
        thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get)
            .min(MAX_WORKERS)
            .min(count / ROWS_PER_WORKER)
    } else {
        1
    };
    let digests = tracing::info_span!("delivery_prepare_prefix_rows", workers)
        .in_scope(|| prefix.read(workers))?;
    let chain = tracing::info_span!("delivery_fold_source_prefix").in_scope(|| {
        let mut last = Chain::start();
        digests
            .iter()
            .map(|(_, sent)| {
                last = last.next(sent)?;
                Ok(last)
            })
            .collect::<Result<Vec<_>, AppError>>()
    })?;
    tracing::info_span!("delivery_store_prepared")
        .in_scope(|| queue.keep_prepared(source, &reading.recipe, digests))?;
    Ok(chain)
}

struct Prefix<'a> {
    messages: &'a Messages,
    prepared: &'a Prepared,
    attempt: &'a str,
    reading: &'a Reading,
}

impl Prefix<'_> {
    fn read(&self, workers: usize) -> Result<Vec<Digests>, AppError> {
        let count = self.messages.len();
        if workers == 1 {
            return self.read_range(0..count);
        }
        let width = count.div_ceil(workers);
        thread::scope(|scope| {
            let tasks = (width..count)
                .step_by(width)
                .map(|start| {
                    thread::Builder::new().spawn_scoped(scope, move || {
                        self.read_range(start..(start + width).min(count))
                    })
                })
                .collect::<std::io::Result<Vec<_>>>()
                .map_err(AppError::io)?;
            let mut digests = self.read_range(0..width)?;
            digests.reserve_exact(count - width);
            for task in tasks {
                digests.extend(
                    task.join()
                        .map_err(|_| AppError::internal("source prefix worker failed"))??,
                );
            }
            Ok(digests)
        })
    }

    fn read_range(&self, range: Range<usize>) -> Result<Vec<Digests>, AppError> {
        let mut rows = self.messages.rows_from(range.start)?;
        let mut digests = Vec::with_capacity(range.len());
        let end = range.end;
        for position in range {
            let raw = rows
                .next()
                .transpose()?
                .ok_or_else(|| AppError::internal("source prefix ended early"))?;
            let read = read_digest(raw.as_ref())?;
            // Attachments may point to files that have changed on disk.
            let sent = if raw.attachments.is_empty()
                && let Some(sent) = self.prepared.sent(position, &read)
            {
                sent.to_owned()
            } else {
                let mut message = raw.into_owned();
                prepare(
                    &mut message,
                    self.attempt,
                    &self.reading.attachments,
                    self.reading.policy,
                )?;
                Chain::message_digest(&message)?
            };
            digests.push((read, sent));
        }
        if end == self.messages.len() {
            rows.next().transpose()?;
        }
        Ok(digests)
    }
}
