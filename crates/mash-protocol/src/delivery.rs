//! Durable pending uploads and acknowledged source checkpoints.
//!
//! The queue is one SQLite database (`store`), owned by one ingestion
//! client at a time through `writer.lock`. Sealing a job commits its
//! immutable commands in one transaction. Acknowledging a command commits
//! the receipt, deletes the command and, with a job's last command, its
//! source's checkpoint and base, in one transaction. An interruption leaves
//! the queue as its last commit: what was sent and not acknowledged is sent
//! again, and the service answers it with its stored receipt.
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Arc;

use mash_ingest::ingestion::{Command, Outcome, Receipt, Source, Stamp, Upload};
use mash_model::{AppError, file_lock::FileLock, platform::durable};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

pub mod inbox;
mod status;
pub use status::{Status, inspect, instance};
pub mod base;
mod batches;
pub mod capture;
mod legacy;
mod reading;
pub mod scan;
mod sealing;
mod store;
pub(crate) use sealing::Sealed;

const QUEUE_OWNED: &str = "another ingestion client owns the upload queue";

/// Another process, such as `mash index --watch`, holds this machine's
/// upload queue, so this one cannot ingest until it lets go.
pub fn queue_owned(error: &AppError) -> bool {
    error.error.kind == crate::ErrorKind::Usage && error.error.message == QUEUE_OWNED
}

const MAX_QUEUE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_UPLOAD_BYTES: usize = mash_ingest::ingestion::MAX_COMMAND_BYTES + 4096;

pub fn target(config: &crate::config::SharedConfig) -> String {
    blake3::hash(
        format!(
            "{}\n{}\n{}",
            config.api_url.trim_end_matches('/'),
            config.group_id,
            config.node_id
        )
        .as_bytes(),
    )
    .to_hex()
    .to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub source: Source,
    pub stamp: Stamp,
}

/// Which history database a queue's record of uploads is about. It is raised
/// only by a release whose service starts a new, empty history database, as
/// 0.5 did when it left `TimescaleDB`: that service has none of what earlier
/// queues say was uploaded, so such a queue is discarded and every source is
/// read again. A state written before this field existed counts as 0.
const GENERATION: u32 = 1;

/// The queue's record of delivery: whose it is and the last receipt.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
    generation: u32,
    target: String,
    instance: String,
    acknowledged: u64,
    history_revision: u64,
    last_digest: String,
    last_outcome: Outcome,
}

/// A sealed job: its commands' sequences and what their acknowledgement leaves.
struct Job {
    first: u64,
    last: u64,
    checkpoint: Option<Checkpoint>,
    /// The base this source's commit leaves, kept once it is applied.
    base: Option<base::SourceBase>,
    /// Whether the commit continues an earlier base rather than sending the
    /// whole source; not being applied then means send the whole source.
    delta: bool,
}

/// A job's row: first, last, checkpoint, base and delta.
type JobRow = (i64, i64, Option<String>, Option<String>, bool);

/// The boundaries of the queue's durable steps, where tests interrupt them:
/// written but not committed, and committed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Boundary {
    Sealing,
    Acknowledging,
    Acknowledged,
    Importing,
    Imported,
}

/// A test's interruption of a durable step; nothing else sets one.
#[derive(Default)]
struct Interrupt(#[cfg(test)] Option<Hook>);

#[cfg(test)]
type Hook = Box<dyn FnMut(Boundary) -> Result<(), AppError> + Send>;

impl Interrupt {
    #[cfg_attr(
        not(test),
        expect(
            clippy::unused_self,
            clippy::unnecessary_wraps,
            reason = "only tests interrupt"
        )
    )]
    fn at(&mut self, boundary: Boundary) -> Result<(), AppError> {
        #[cfg(test)]
        if let Some(interrupt) = &mut self.0 {
            return interrupt(boundary);
        }
        let _ = boundary;
        Ok(())
    }
}

pub struct Queue {
    directory: PathBuf,
    connection: Connection,
    delivery: Delivery,
    /// The queue's writer lock. Each source being parsed for this queue
    /// holds it too, so it is released only when the last parse ends.
    #[cfg(test)]
    writer: Arc<FileLock>,
    #[cfg(not(test))]
    _writer: FileLock,
    /// A delta commit acknowledged as not applied, whose source must be sent
    /// whole.
    rejected_delta: Option<Source>,
    interrupt: Interrupt,
}

impl Queue {
    /// `target` binds queued history to the endpoint, group and machine identity.
    /// Credentials must never be part of this value.
    pub fn open(directory: &Path, target: &str) -> Result<Self, AppError> {
        Self::admit(directory, target, Interrupt::default())
    }

    fn admit(directory: &Path, target: &str, mut interrupt: Interrupt) -> Result<Self, AppError> {
        durable::directory(directory).map_err(AppError::io)?;
        let lock = durable::lock(&directory.join("writer.lock"))
            .map_err(AppError::io)?
            .ok_or_else(|| AppError::usage(QUEUE_OWNED))?;
        let mut connection = store::open(directory)?;
        let mut delivery = if store::holds_queue(&connection)? {
            store::delivery(&connection)?.ok_or_else(store::invalid)?
        } else {
            legacy::create(&mut connection, directory, target, &mut interrupt)?
        };
        legacy::remove(directory)?;
        if delivery.generation != GENERATION {
            // Uploads queued for the earlier database go with its record.
            delivery = store::fresh(target)?;
            let transaction = connection
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(AppError::database)?;
            store::clear(&transaction)?;
            store::save_delivery(&transaction, &delivery)?;
            transaction.commit().map_err(AppError::database)?;
        }
        if delivery.target != target {
            return Err(AppError::configuration(
                "upload queue belongs to another server or machine",
            ));
        }
        Ok(Self {
            directory: directory.into(),
            connection,
            delivery,
            #[cfg(test)]
            writer: Arc::new(lock),
            #[cfg(not(test))]
            _writer: lock,
            rejected_delta: None,
            interrupt,
        })
    }

    /// A share of the queue's writer lock, for a parse of one of its sources.
    #[cfg(test)]
    pub(crate) fn writer(&self) -> Arc<FileLock> {
        self.writer.clone()
    }

    pub fn instance(&self) -> &str {
        &self.delivery.instance
    }

    /// Archive import starts a machine before its first native-history upload.
    /// Hold this queue's writer lock until the import request has completed.
    pub fn require_pristine(&self) -> Result<(), AppError> {
        let used: bool = self
            .connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM checkpoints) OR EXISTS(SELECT 1 FROM jobs)",
                [],
                |row| row.get(0),
            )
            .map_err(AppError::database)?;
        if self.delivery.acknowledged != 0 || used {
            return Err(AppError::usage(
                "import requires a newly configured machine with an unused upload queue",
            ));
        }
        Ok(())
    }

    fn checkpoint(&self, source: &Source) -> Result<Option<Stamp>, AppError> {
        let stamp: Option<String> = self
            .connection
            .prepare_cached("SELECT stamp FROM checkpoints WHERE source = ?1")
            .and_then(|mut statement| {
                statement
                    .query_row([source_key(source)], |row| row.get(0))
                    .optional()
            })
            .map_err(AppError::database)?;
        stamp
            .map(|stamp| serde_json::from_str(&stamp).map_err(|_| store::invalid()))
            .transpose()
    }

    pub fn checkpoint_matches(&self, source: &Source, stamp: &Stamp) -> Result<bool, AppError> {
        Ok(self.checkpoint(source)?.as_ref() == Some(stamp))
    }

    pub fn needs_reinterpretation(&self, source: &Source, recipe: &str) -> Result<bool, AppError> {
        Ok(self.checkpoint(source)?.is_some_and(|stamp| {
            !current_interpretation(source.provider, &stamp)
                || !stamp.fingerprint.starts_with(recipe)
        }))
    }

    pub fn front(&self) -> Result<Option<Upload>, AppError> {
        let sequence = self
            .delivery
            .acknowledged
            .checked_add(1)
            .ok_or_else(|| AppError::usage("upload sequence exhausted"))?;
        let row: Option<(i64, Vec<u8>)> = self
            .connection
            .query_row(
                "SELECT sequence, upload FROM commands ORDER BY sequence LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(AppError::database)?;
        let Some((first, bytes)) = row else {
            return Ok(None);
        };
        self.decode_upload(first, &bytes, sequence).map(Some)
    }

    fn decode_upload(&self, first: i64, bytes: &[u8], sequence: u64) -> Result<Upload, AppError> {
        if store::unsigned(first)? != sequence {
            return Err(AppError::database_data(
                "upload queue contains a sequence gap",
            ));
        }
        if bytes.len() > MAX_UPLOAD_BYTES {
            return Err(AppError::database_data(
                "queued upload exceeds its byte limit",
            ));
        }
        let upload: Upload = serde_json::from_slice(bytes)
            .map_err(|_| AppError::database_data("invalid upload queue command"))?;
        upload.validate()?;
        if upload.instance != self.delivery.instance || upload.sequence != sequence {
            return Err(AppError::database_data(
                "upload queue sequence or identity mismatch",
            ));
        }
        Ok(upload)
    }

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
        upload.verify_receipt(receipt)?;
        if receipt.history_revision < self.delivery.history_revision {
            return Err(AppError::usage(
                "ingestion receipt moves history revision backwards",
            ));
        }
        let job = self.job(receipt.sequence)?;
        let next = Delivery {
            acknowledged: receipt.sequence,
            history_revision: receipt.history_revision,
            last_digest: receipt.digest.clone(),
            last_outcome: receipt.outcome.clone(),
            ..self.delivery.clone()
        };
        let applied = receipt.outcome == Outcome::Applied;
        // A source commit leaves its base only once applied; any other
        // outcome leaves the service's contribution unknown to this guess.
        let source_commit = matches!(
            upload.command,
            Command::CommitSource { .. } | Command::RemoveSource { .. }
        );
        let finished = receipt.sequence == job.last;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(AppError::database)?;
        store::save_delivery(&transaction, &next)?;
        transaction
            .execute(
                "DELETE FROM commands WHERE sequence = ?1",
                [store::signed(receipt.sequence)?],
            )
            .map_err(AppError::database)?;
        if finished {
            transaction
                .execute(
                    "DELETE FROM jobs WHERE first = ?1",
                    [store::signed(job.first)?],
                )
                .map_err(AppError::database)?;
            if let Some(checkpoint) = &job.checkpoint {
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
                if source_commit {
                    base::keep(
                        &transaction,
                        &checkpoint.source,
                        job.base.as_ref().filter(|_| applied),
                    )?;
                }
            }
        }
        self.interrupt.at(Boundary::Acknowledging)?;
        transaction.commit().map_err(AppError::database)?;
        self.delivery = next;
        if finished
            && source_commit
            && job.delta
            && !applied
            && let Some(checkpoint) = job.checkpoint
        {
            self.rejected_delta = Some(checkpoint.source);
        }
        self.interrupt.at(Boundary::Acknowledged)?;
        if finished && self.front()?.is_none() {
            store::reclaim(&self.connection)?;
        }
        Ok(())
    }

    /// The sealed job holding `sequence`.
    fn job(&self, sequence: u64) -> Result<Job, AppError> {
        let row: Option<JobRow> = self
            .connection
            .query_row(
                "SELECT first, last, checkpoint, base, delta FROM jobs WHERE first <= ?1 AND last >= ?1",
                [store::signed(sequence)?],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .optional()
            .map_err(AppError::database)?;
        let (first, last, checkpoint, base, delta) =
            row.ok_or_else(|| AppError::database_data("missing upload job"))?;
        Ok(Job {
            first: store::unsigned(first)?,
            last: store::unsigned(last)?,
            checkpoint: decode(checkpoint)?,
            base: decode(base)?,
            delta,
        })
    }
}

fn decode<T: serde::de::DeserializeOwned>(text: Option<String>) -> Result<Option<T>, AppError> {
    text.map(|text| serde_json::from_str(&text).map_err(|_| store::invalid()))
        .transpose()
}

fn source_key(source: &Source) -> String {
    format!("{}:{}", source.provider.as_str(), source.key)
}

/// Whether a checkpoint's stamp was read under its agent's current
/// interpretation; another version's source is read again.
fn current_interpretation(provider: crate::provider::Provider, stamp: &Stamp) -> bool {
    stamp.interpretation_version == mash_ingest::certificate::interpretation_version(provider)
}

/// Whether the checkpoint kept under `key` ([`source_key`]) is current. A key
/// naming no agent this build knows is not.
fn current_checkpoint(key: &str, stamp: &Stamp) -> bool {
    key.split_once(':')
        .and_then(|(provider, _)| provider.parse().ok())
        .is_some_and(|provider| current_interpretation(provider, stamp))
}

#[cfg(test)]
mod tests;
