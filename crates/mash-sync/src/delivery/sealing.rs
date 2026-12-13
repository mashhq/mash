//! Sealing a job of immutable commands into the queue before delivery.
use super::{Checkpoint, Job, MAX_QUEUE_BYTES, Queue, base, command_name, encode, job_name, write};
use mash_model::{AppError, platform::durable};
use mash_silver::ingestion::{Command, Source, Upload};

/// What a sealed source job leaves besides its commands.
#[derive(Default)]
pub(crate) struct Sealed {
    pub(crate) base: Option<base::SourceBase>,
    pub(crate) delta: bool,
}

impl Queue {
    /// The iterator is consumed into private files before the job becomes
    /// deliverable. A parser error leaves the published queue untouched.
    pub fn enqueue(
        &mut self,
        commands: impl IntoIterator<Item = Result<Command, AppError>>,
        checkpoint: Option<Checkpoint>,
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

    /// Seal a job from `commands`; `sealed` reads what the consumed commands
    /// leave for the job's acknowledgement.
    pub(crate) fn seal<I: Iterator<Item = Result<Command, AppError>>>(
        &mut self,
        commands: &mut I,
        checkpoint: Option<Checkpoint>,
        sealed: impl FnOnce(&I) -> Sealed,
    ) -> Result<(), AppError> {
        let jobs = self.jobs()?;
        let previous = jobs
            .last()
            .map_or(self.state.acknowledged, |(_, job)| job.last);
        let first = previous
            .checked_add(1)
            .ok_or_else(|| AppError::usage("upload sequence exhausted"))?;
        let queued = jobs
            .iter()
            .fold(0u64, |total, (_, job)| total.saturating_add(job.bytes));
        let mut builder = tempfile::Builder::new();
        builder.prefix(".capture-");
        mash_model::platform::private_tempdir(&mut builder);
        let staging = builder.tempdir_in(&self.directory).map_err(AppError::io)?;
        let mut sequence = first;
        let mut bytes = 0u64;
        let mut last_command = None;
        let mut source_checkpoint = None;
        for command in commands.by_ref() {
            let upload = Upload::new(self.state.instance.clone(), sequence, command?)?;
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
            let encoded = encode(&upload)?;
            bytes = bytes.saturating_add(encoded.len() as u64);
            if queued.saturating_add(bytes) > MAX_QUEUE_BYTES {
                return Err(AppError::usage(
                    "pending uploads exceed the disk queue limit",
                ));
            }
            durable::replace(&staging.path().join(command_name(sequence)), &encoded)
                .map_err(AppError::io)?;
            last_command = Some(upload.command);
            sequence = sequence
                .checked_add(1)
                .ok_or_else(|| AppError::usage("upload sequence exhausted"))?;
        }
        let Some(last_command) = last_command else {
            return Err(AppError::usage("an upload job must contain a command"));
        };
        if checkpoint.is_some()
            && !matches!(
                last_command,
                Command::CommitSource { .. }
                    | Command::RemoveSource { .. }
                    | Command::ObserveSource { .. }
            )
        {
            return Err(AppError::usage(
                "a source checkpoint requires a committed source command",
            ));
        }
        if let Some(checkpoint) = &checkpoint {
            let matches =
                match &last_command {
                    Command::CommitSource { attempt, .. } => source_checkpoint
                        .as_ref()
                        .is_some_and(|(started, captured)| {
                            started == attempt
                                && captured.source == checkpoint.source
                                && captured.stamp == checkpoint.stamp
                        }),
                    Command::RemoveSource { source, stamp, .. }
                    | Command::ObserveSource { source, stamp, .. } => {
                        source == &checkpoint.source && stamp == &checkpoint.stamp
                    }
                    _ => false,
                };
            if !matches {
                return Err(AppError::usage(
                    "checkpoint does not match the captured source",
                ));
            }
        }
        let Sealed { base, delta } = sealed(commands);
        let job = Job {
            first,
            last: sequence - 1,
            bytes,
            checkpoint,
            base,
            delta,
        };
        write(&staging.path().join("job.json"), &job)?;
        durable::publish_directory(staging.path(), &self.directory.join(job_name(first)))
            .map_err(AppError::io)
    }
}
