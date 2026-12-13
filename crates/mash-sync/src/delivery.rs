//! Durable pending uploads and acknowledged source checkpoints.
//!
//! A sealed job contains immutable commands. Its receipt advances the small
//! state file before the corresponding command is removed. Reopening cleans
//! acknowledged remnants and retains everything whose outcome is unknown.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use mash_model::{AppError, file_lock::FileLock, platform::durable};
use mash_silver::ingestion::{Command, Outcome, Receipt, Source, Stamp, Upload};
use serde::{Deserialize, Serialize};

pub mod inbox;
mod status;
pub use status::{Status, inspect, instance};
pub mod base;
pub mod capture;
mod reading;
pub mod scan;
mod sealing;
pub(crate) use sealing::Sealed;

const MAX_STATE_BYTES: usize = 32 * 1024 * 1024;
const QUEUE_OWNED: &str = "another ingestion client owns the upload queue";

/// Another process, such as `mash index --watch`, holds this machine's
/// upload queue, so this one cannot ingest until it lets go.
pub fn queue_owned(error: &AppError) -> bool {
    error.error.kind == crate::ErrorKind::Usage && error.error.message == QUEUE_OWNED
}

const MAX_QUEUE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_UPLOAD_BYTES: usize = mash_silver::ingestion::MAX_COMMAND_BYTES + 4096;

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

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    #[serde(default)]
    generation: u32,
    target: String,
    instance: String,
    acknowledged: u64,
    history_revision: u64,
    last_digest: String,
    last_outcome: Outcome,
    checkpoints: BTreeMap<String, Stamp>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    first: u64,
    last: u64,
    bytes: u64,
    checkpoint: Option<Checkpoint>,
    /// The base this source's commit leaves, kept once it is applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<base::SourceBase>,
    /// Whether the commit continues an earlier base rather than sending the
    /// whole source; not being applied then means send the whole source.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    delta: bool,
}

pub struct Queue {
    directory: PathBuf,
    state: State,
    _lock: FileLock,
    /// A delta commit acknowledged as not applied, whose source must be sent
    /// whole.
    rejected_delta: Option<Source>,
    #[cfg(test)]
    fail_after_state_commit: bool,
}

impl Queue {
    /// `target` binds queued history to the endpoint, group and machine identity.
    /// Credentials must never be part of this value.
    pub fn open(directory: &Path, target: &str) -> Result<Self, AppError> {
        durable::directory(directory).map_err(AppError::io)?;
        let lock = durable::lock(&directory.join("writer.lock"))
            .map_err(AppError::io)?
            .ok_or_else(|| AppError::usage(QUEUE_OWNED))?;
        let path = directory.join("state.json");
        let stored = match durable::read(&path, MAX_STATE_BYTES) {
            Ok(bytes) => Some(
                serde_json::from_slice::<State>(&bytes)
                    .map_err(|_| AppError::database_data("invalid upload queue state"))?,
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(AppError::io(error)),
        };
        let state = match stored {
            Some(state) if state.generation == GENERATION => state,
            earlier => {
                if earlier.is_some() {
                    // Uploads queued for the earlier database go with its record.
                    for path in durable::directories(directory).map_err(AppError::io)? {
                        durable::remove_directory(&path).map_err(AppError::io)?;
                    }
                }
                Self::forget_bases(directory)?;
                let mut random = [0u8; 32];
                getrandom::fill(&mut random)
                    .map_err(|_| AppError::internal("could not create ingestion identity"))?;
                let state = State {
                    generation: GENERATION,
                    target: target.into(),
                    instance: blake3::hash(&random).to_hex().to_string(),
                    acknowledged: 0,
                    history_revision: 0,
                    last_digest: String::new(),
                    last_outcome: Outcome::Applied,
                    checkpoints: BTreeMap::new(),
                };
                write(&path, &state)?;
                state
            }
        };
        if state.target != target {
            return Err(AppError::configuration(
                "upload queue belongs to another server or machine",
            ));
        }
        let queue = Self {
            directory: directory.into(),
            state,
            _lock: lock,
            rejected_delta: None,
            #[cfg(test)]
            fail_after_state_commit: false,
        };
        for path in durable::directories(directory).map_err(AppError::io)? {
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".capture-"))
            {
                durable::remove_directory(&path).map_err(AppError::io)?;
            }
        }
        queue.jobs()?;
        Ok(queue)
    }

    pub fn instance(&self) -> &str {
        &self.state.instance
    }

    /// Archive import starts a machine before its first native-history upload.
    /// Hold this queue's writer lock until the import request has completed.
    pub fn require_pristine(&self) -> Result<(), AppError> {
        if self.state.acknowledged != 0
            || !self.state.checkpoints.is_empty()
            || !self.jobs()?.is_empty()
        {
            return Err(AppError::usage(
                "import requires a newly configured machine with an unused upload queue",
            ));
        }
        Ok(())
    }

    pub fn checkpoint_matches(&self, source: &Source, stamp: &Stamp) -> bool {
        self.state.checkpoints.get(&source_key(source)) == Some(stamp)
    }

    pub fn needs_reinterpretation(&self, source: &Source, recipe: &str) -> bool {
        self.state
            .checkpoints
            .get(&source_key(source))
            .is_some_and(|stamp| {
                stamp.interpretation_version != mash_silver::certificate::INTERPRETATION_VERSION
                    || !stamp.fingerprint.starts_with(recipe)
            })
    }

    pub fn front(&self) -> Result<Option<Upload>, AppError> {
        let jobs = self.jobs()?;
        let Some((path, job)) = jobs.first() else {
            return Ok(None);
        };
        let sequence = self
            .state
            .acknowledged
            .checked_add(1)
            .ok_or_else(|| AppError::usage("upload sequence exhausted"))?;
        let upload: Upload = read(&path.join(command_name(sequence)), MAX_UPLOAD_BYTES)?;
        upload.validate()?;
        if upload.instance != self.state.instance
            || upload.sequence != sequence
            || sequence > job.last
        {
            return Err(AppError::database_data(
                "upload queue sequence or identity mismatch",
            ));
        }
        Ok(Some(upload))
    }

    pub fn acknowledge(&mut self, receipt: &Receipt) -> Result<(), AppError> {
        if receipt.sequence == self.state.acknowledged
            && receipt.instance == self.state.instance
            && receipt.digest == self.state.last_digest
            && receipt.history_revision == self.state.history_revision
            && receipt.outcome == self.state.last_outcome
        {
            self.jobs()?;
            return Ok(());
        }
        let upload = self
            .front()?
            .ok_or_else(|| AppError::usage("no upload awaits acknowledgement"))?;
        upload.verify_receipt(receipt)?;
        if receipt.history_revision < self.state.history_revision {
            return Err(AppError::usage(
                "ingestion receipt moves history revision backwards",
            ));
        }
        let jobs = self.jobs()?;
        let (path, job) = jobs
            .first()
            .ok_or_else(|| AppError::database_data("missing upload job"))?;
        let mut next = State {
            generation: self.state.generation,
            target: self.state.target.clone(),
            instance: self.state.instance.clone(),
            acknowledged: receipt.sequence,
            history_revision: receipt.history_revision,
            last_digest: receipt.digest.clone(),
            last_outcome: receipt.outcome.clone(),
            checkpoints: self.state.checkpoints.clone(),
        };
        if receipt.sequence == job.last
            && receipt.outcome == Outcome::Applied
            && let Some(checkpoint) = &job.checkpoint
        {
            next.checkpoints
                .insert(source_key(&checkpoint.source), checkpoint.stamp.clone());
        }
        write(&self.directory.join("state.json"), &next)?;
        self.state = next;
        // A source commit leaves its base only once applied; any other
        // outcome leaves the service's contribution unknown to this guess.
        if receipt.sequence == job.last
            && matches!(
                upload.command,
                Command::CommitSource { .. } | Command::RemoveSource { .. }
            )
            && let Some(checkpoint) = &job.checkpoint
        {
            let applied = receipt.outcome == Outcome::Applied;
            self.keep_base(&checkpoint.source, job.base.as_ref().filter(|_| applied))?;
            if job.delta && !applied {
                self.rejected_delta = Some(checkpoint.source.clone());
            }
        }
        #[cfg(test)]
        if self.fail_after_state_commit {
            return Err(AppError::internal(
                "simulated interruption after receipt persistence",
            ));
        }
        durable::remove_file(&path.join(command_name(receipt.sequence))).map_err(AppError::io)?;
        self.jobs()?;
        Ok(())
    }

    fn jobs(&self) -> Result<Vec<(PathBuf, Job)>, AppError> {
        let mut jobs = Vec::new();
        let mut expected = self
            .state
            .acknowledged
            .checked_add(1)
            .ok_or_else(|| AppError::usage("upload sequence exhausted"))?;
        for path in durable::directories(&self.directory).map_err(AppError::io)? {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if name.starts_with(".capture-") || name == "inbox-reports" {
                continue;
            }
            if !name.starts_with("job-") {
                return Err(AppError::database_data("unexpected upload queue directory"));
            }
            let job: Job = read(&path.join("job.json"), MAX_STATE_BYTES)?;
            if job.first == 0
                || job.last < job.first
                || job.bytes > MAX_QUEUE_BYTES
                || name != job_name(job.first)
            {
                return Err(AppError::database_data("invalid upload job manifest"));
            }
            if job.last <= self.state.acknowledged {
                durable::remove_directory(&path).map_err(AppError::io)?;
                continue;
            }
            if expected < job.first || expected > job.last {
                return Err(AppError::database_data(
                    "upload queue contains a sequence gap",
                ));
            }
            expected = job
                .last
                .checked_add(1)
                .ok_or_else(|| AppError::usage("upload sequence exhausted"))?;
            jobs.push((path, job));
        }
        Ok(jobs)
    }
}

fn source_key(source: &Source) -> String {
    format!("{}:{}", source.provider.as_str(), source.key)
}
fn command_name(sequence: u64) -> String {
    format!("{sequence:020}.json")
}
fn job_name(sequence: u64) -> String {
    format!("job-{sequence:020}")
}

fn encode(value: &impl Serialize) -> Result<Vec<u8>, AppError> {
    serde_json::to_vec(value).map_err(|_| AppError::internal("could not encode upload state"))
}
fn write(path: &Path, value: &impl Serialize) -> Result<(), AppError> {
    let bytes = encode(value)?;
    if bytes.len() > MAX_STATE_BYTES {
        return Err(AppError::usage("upload state exceeds its byte limit"));
    }
    durable::replace(path, &bytes).map_err(AppError::io)
}
fn read<T: serde::de::DeserializeOwned>(path: &Path, limit: usize) -> Result<T, AppError> {
    let bytes = durable::read(path, limit).map_err(AppError::io)?;
    serde_json::from_slice(&bytes).map_err(|_| AppError::database_data("invalid upload queue file"))
}

#[cfg(test)]
mod tests;
