//! Sealing a job of immutable commands into the queue before delivery.
use super::{Boundary, Checkpoint, MAX_QUEUE_BYTES, Queue, base, store};
use mash_ingest::ingestion::{Command, Source, Upload};
use mash_model::AppError;
use rusqlite::{Connection, TransactionBehavior, params};

/// What a sealed source job leaves besides its commands.
#[derive(Default)]
pub(crate) struct Sealed {
    pub(crate) base: Option<base::SourceBase>,
    pub(crate) delta: bool,
}

impl Queue {
    /// The iterator is consumed inside the job's transaction, which commits
    /// only once every command is in. A parser error leaves the queue as it was.
    pub fn enqueue(
        &mut self,
        commands: impl IntoIterator<Item = Result<Command, AppError>>,
        checkpoint: Option<&Checkpoint>,
    ) -> Result<(), AppError> {
        let mut commands = commands.into_iter();
        self.seal(&mut commands, checkpoint, |_| Sealed::default())
    }

    /// The source delta whose commit was just acknowledged as not applied.
    pub fn take_rejected_delta(&mut self) -> Option<Source> {
        self.rejected_delta.take()
    }

    pub fn has_rejected_delta(&self) -> bool {
        self.rejected_delta.is_some()
    }

    /// Keep a group of jobs in one transaction until delivery needs them.
    /// Only this staging transaction can outlive a queue method.
    pub(crate) fn begin_seal_group(&self) -> Result<(), AppError> {
        if self.connection.is_autocommit() {
            self.connection
                .execute_batch("BEGIN IMMEDIATE")
                .map_err(AppError::database)?;
        }
        Ok(())
    }

    pub(crate) fn commit_seal_group(&mut self) -> Result<(), AppError> {
        if !self.connection.is_autocommit() {
            self.interrupt.at(Boundary::Sealing)?;
            tracing::info_span!("delivery_seal_commit", grouped = true).in_scope(|| {
                self.connection
                    .execute_batch("COMMIT")
                    .map_err(AppError::database)
            })?;
        }
        Ok(())
    }

    /// Seal a job from `commands`; `sealed` reads what the consumed commands
    /// leave for the job's acknowledgement.
    #[tracing::instrument(name = "delivery_seal", skip_all)]
    pub(crate) fn seal<I: Iterator<Item = Result<Command, AppError>>>(
        &mut self,
        commands: &mut I,
        checkpoint: Option<&Checkpoint>,
        sealed: impl FnOnce(&I) -> Sealed,
    ) -> Result<(), AppError> {
        let delivery = &self.delivery;
        if !self.connection.is_autocommit() {
            let savepoint = self.connection.savepoint().map_err(AppError::database)?;
            stage_job(&savepoint, delivery, commands, checkpoint, sealed)?;
            return savepoint.commit().map_err(AppError::database);
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(AppError::database)?;
        let (commands, bytes) = stage_job(&transaction, delivery, commands, checkpoint, sealed)?;
        self.interrupt.at(Boundary::Sealing)?;
        tracing::info_span!("delivery_seal_commit", commands, bytes)
            .in_scope(|| transaction.commit().map_err(AppError::database))
    }

    /// Upload selection is allowed only after the staging transaction commits.
    pub(super) fn require_sealed(&self) -> Result<(), AppError> {
        if !self.connection.is_autocommit() {
            return Err(AppError::internal(
                "pending uploads have not been committed",
            ));
        }
        Ok(())
    }
}

fn stage_job<I: Iterator<Item = Result<Command, AppError>>>(
    transaction: &Connection,
    delivery: &super::Delivery,
    commands: &mut I,
    checkpoint: Option<&Checkpoint>,
    sealed: impl FnOnce(&I) -> Sealed,
) -> Result<(u64, u64), AppError> {
    let (previous, queued): (Option<i64>, i64) = transaction
        .query_row(
            "SELECT max(last), coalesce(sum(bytes), 0) FROM jobs",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .map_err(AppError::database)?;
    let previous = previous.map_or(Ok(delivery.acknowledged), store::unsigned)?;
    let queued = store::unsigned(queued)?;
    let first = previous
        .checked_add(1)
        .ok_or_else(|| AppError::usage("upload sequence exhausted"))?;
    let mut sequence = first;
    let mut bytes = 0u64;
    let mut last_command = None;
    let mut source_checkpoint = None;
    {
        let mut insert = transaction
            .prepare("INSERT INTO commands VALUES (?1, ?2)")
            .map_err(AppError::database)?;
        while let Some(command) =
            tracing::info_span!("delivery_capture_command").in_scope(|| commands.next())
        {
            let _stage = tracing::info_span!("delivery_stage_command").entered();
            let upload = Upload::new(delivery.instance.clone(), sequence, command?)?;
            if let Command::BeginSource {
                attempt,
                source,
                stamp,
                ..
            } = &upload.command
            {
                source_checkpoint = Some((
                    attempt.clone(),
                    Checkpoint {
                        source: source.clone(),
                        stamp: stamp.clone(),
                    },
                ));
            }
            let encoded = serde_json::to_vec(&upload)
                .map_err(|_| AppError::internal("could not encode upload state"))?;
            bytes = bytes.saturating_add(encoded.len() as u64);
            if queued.saturating_add(bytes) > MAX_QUEUE_BYTES {
                return Err(AppError::usage(
                    "pending uploads exceed the disk queue limit",
                ));
            }
            insert
                .execute(params![store::signed(sequence)?, encoded])
                .map_err(AppError::database)?;
            last_command = Some(upload.command);
            sequence = sequence
                .checked_add(1)
                .ok_or_else(|| AppError::usage("upload sequence exhausted"))?;
        }
    }
    let Some(last_command) = last_command else {
        return Err(AppError::usage("an upload job must contain a command"));
    };
    if let Some(checkpoint) = checkpoint {
        verify(checkpoint, &last_command, source_checkpoint.as_ref())?;
    }
    let Sealed { base, delta } = sealed(commands);
    transaction
        .execute(
            "INSERT INTO jobs VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                store::signed(first)?,
                store::signed(sequence - 1)?,
                store::signed(bytes)?,
                checkpoint.map(store::json).transpose()?,
                base.as_ref().map(store::json).transpose()?,
                delta,
            ],
        )
        .map_err(AppError::database)?;
    Ok((sequence - first, bytes))
}

/// A job's checkpoint names the source its last command commits, removes or
/// observes, at the stamp it was captured with.
fn verify(
    checkpoint: &Checkpoint,
    last: &Command,
    begun: Option<&(String, Checkpoint)>,
) -> Result<(), AppError> {
    let matches = match last {
        Command::CommitSource { attempt, .. } => begun.is_some_and(|(started, captured)| {
            started == attempt
                && captured.source == checkpoint.source
                && captured.stamp == checkpoint.stamp
        }),
        Command::RemoveSource { source, stamp, .. }
        | Command::ObserveSource { source, stamp, .. } => {
            source == &checkpoint.source && stamp == &checkpoint.stamp
        }
        _ => {
            return Err(AppError::usage(
                "a source checkpoint requires a committed source command",
            ));
        }
    };
    if matches {
        Ok(())
    } else {
        Err(AppError::usage(
            "checkpoint does not match the captured source",
        ))
    }
}
