//! The upload queue as earlier releases kept it: `state.json` with every
//! source's checkpoint, a folder of numbered command files per job and a
//! `base-<hash>.json` per delta source. The first open by this release
//! imports it into the database in the transaction that creates it; until
//! then status reads it as it is. Remove this module once no supported
//! release writes that layout.
use super::{
    Boundary, Checkpoint, Delivery, GENERATION, Interrupt, MAX_QUEUE_BYTES, MAX_UPLOAD_BYTES,
    Status, base::SourceBase, store,
};
use mash_model::{AppError, platform::durable};
use mash_silver::ingestion::{Outcome, Stamp, Upload};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

const STATE: &str = "state.json";
const MAX_STATE_BYTES: usize = 32 * 1024 * 1024;
const MAX_BASE_BYTES: usize = 256 * 1024 * 1024;

#[derive(Deserialize)]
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    first: u64,
    last: u64,
    bytes: u64,
    checkpoint: Option<Checkpoint>,
    #[serde(default)]
    base: Option<SourceBase>,
    #[serde(default)]
    delta: bool,
}

/// What an earlier release left, read without changing it.
pub(super) struct Earlier {
    state: State,
    /// Jobs not yet wholly acknowledged, in sequence order.
    jobs: Vec<(PathBuf, Job)>,
}

fn refused(directory: &Path, reason: &str) -> AppError {
    AppError::database_data(format!(
        "the upload queue in {} was written by an earlier release and cannot be converted: {reason}. Its files are unchanged",
        directory.display()
    ))
}

fn decode<T: serde::de::DeserializeOwned>(
    directory: &Path,
    path: &Path,
    limit: usize,
) -> Result<T, AppError> {
    let bytes = durable::read(path, limit).map_err(AppError::io)?;
    serde_json::from_slice(&bytes)
        .map_err(|_| refused(directory, &format!("{} is not readable", path.display())))
}

fn job_folders(directory: &Path) -> Result<Vec<PathBuf>, AppError> {
    let folders = match durable::directories(directory) {
        Ok(folders) => folders,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(AppError::io(error)),
    };
    Ok(folders
        .into_iter()
        .filter(|path| name(path).starts_with("job-"))
        .collect())
}

fn name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

/// The earlier queue in `directory`, if there is one. Folders of jobs
/// without the state that numbers them cannot be sent and are refused.
pub(super) fn read(directory: &Path) -> Result<Option<Earlier>, AppError> {
    let path = directory.join(STATE);
    if !path.is_file() {
        if !job_folders(directory)?.is_empty() {
            return Err(refused(directory, "its jobs have no state.json"));
        }
        return Ok(None);
    }
    let state: State = decode(directory, &path, MAX_STATE_BYTES)?;
    let mut jobs = Vec::new();
    if state.generation != GENERATION {
        // Discarded with the history database it describes.
        return Ok(Some(Earlier { state, jobs }));
    }
    let mut expected = state.acknowledged + 1;
    for folder in job_folders(directory)? {
        let job: Job = decode(directory, &folder.join("job.json"), MAX_STATE_BYTES)?;
        if job.first == 0
            || job.last < job.first
            || job.bytes > MAX_QUEUE_BYTES
            || name(&folder) != format!("job-{:020}", job.first)
        {
            return Err(refused(directory, "a job's manifest is invalid"));
        }
        if job.last <= state.acknowledged {
            continue;
        }
        if expected < job.first || expected > job.last {
            return Err(refused(directory, "its jobs leave a gap in the sequence"));
        }
        expected = job.last + 1;
        jobs.push((folder, job));
    }
    Ok(Some(Earlier { state, jobs }))
}

impl Earlier {
    pub(super) fn instance(&self, target: &str) -> Result<Option<String>, AppError> {
        if self.state.generation != GENERATION {
            return Ok(None);
        }
        if self.state.target != target {
            return Err(AppError::configuration(
                "upload queue belongs to another server or machine",
            ));
        }
        Ok(Some(self.state.instance.clone()))
    }

    pub(super) fn status(&self) -> Option<Status> {
        (self.state.generation == GENERATION).then(|| Status {
            pending_commands: self
                .jobs
                .iter()
                .map(|(_, job)| job.last - job.first.max(self.state.acknowledged + 1) + 1)
                .sum(),
            pending_sources: self
                .jobs
                .iter()
                .filter(|(_, job)| job.checkpoint.is_some())
                .count() as u64,
            acknowledged: self.state.acknowledged,
            history_revision: self.state.history_revision,
            reread_sources: self
                .state
                .checkpoints
                .values()
                .filter(|stamp| {
                    stamp.interpretation_version != mash_silver::certificate::INTERPRETATION_VERSION
                })
                .count() as u64,
        })
    }
}

/// Create the queue's tables and record: imported from an earlier
/// release's files when they describe this history database, else new.
/// One transaction; the files are removed only after it commits.
pub(super) fn create(
    connection: &mut Connection,
    directory: &Path,
    target: &str,
    interrupt: &mut Interrupt,
) -> Result<Delivery, AppError> {
    let earlier = read(directory)?.filter(|earlier| earlier.state.generation == GENERATION);
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(AppError::database)?;
    store::create(&transaction)?;
    let delivery = match earlier {
        Some(earlier) => import(&transaction, directory, target, earlier)?,
        None => store::fresh(target)?,
    };
    store::save_delivery(&transaction, &delivery)?;
    interrupt.at(Boundary::Importing)?;
    transaction.commit().map_err(AppError::database)?;
    interrupt.at(Boundary::Imported)?;
    Ok(delivery)
}

fn import(
    transaction: &Connection,
    directory: &Path,
    target: &str,
    earlier: Earlier,
) -> Result<Delivery, AppError> {
    let Earlier { state, jobs } = earlier;
    if state.target != target {
        return Err(AppError::configuration(
            "upload queue belongs to another server or machine",
        ));
    }
    let mut checkpoints = transaction
        .prepare("INSERT INTO checkpoints VALUES (?1, ?2)")
        .map_err(AppError::database)?;
    let mut bases = transaction
        .prepare("INSERT INTO bases VALUES (?1, ?2)")
        .map_err(AppError::database)?;
    for (key, stamp) in &state.checkpoints {
        checkpoints
            .execute(params![key, store::json(stamp)?])
            .map_err(AppError::database)?;
        // A base is a guess the service checks: one that cannot be read is
        // left behind and its source is sent whole.
        let hash = blake3::hash(key.as_bytes()).to_hex();
        if let Ok(bytes) =
            durable::read(&directory.join(format!("base-{hash}.json")), MAX_BASE_BYTES)
            && serde_json::from_slice::<SourceBase>(&bytes).is_ok()
        {
            bases
                .execute(params![key, String::from_utf8_lossy(&bytes)])
                .map_err(AppError::database)?;
        }
    }
    for (folder, job) in jobs {
        transaction
            .execute(
                "INSERT INTO jobs VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    store::signed(job.first)?,
                    store::signed(job.last)?,
                    store::signed(job.bytes)?,
                    job.checkpoint.as_ref().map(store::json).transpose()?,
                    job.base.as_ref().map(store::json).transpose()?,
                    job.delta,
                ],
            )
            .map_err(AppError::database)?;
        for sequence in job.first.max(state.acknowledged + 1)..=job.last {
            let path = folder.join(format!("{sequence:020}.json"));
            let bytes = durable::read(&path, MAX_UPLOAD_BYTES)
                .map_err(|_| refused(directory, &format!("{} is missing", path.display())))?;
            let upload: Upload = serde_json::from_slice(&bytes)
                .map_err(|_| refused(directory, &format!("{} is not readable", path.display())))?;
            if upload.validate().is_err()
                || upload.sequence != sequence
                || upload.instance != state.instance
            {
                return Err(refused(
                    directory,
                    &format!("{} is not this queue's command", path.display()),
                ));
            }
            transaction
                .execute(
                    "INSERT INTO commands VALUES (?1, ?2)",
                    params![store::signed(sequence)?, bytes],
                )
                .map_err(AppError::database)?;
        }
    }
    Ok(Delivery {
        generation: state.generation,
        target: state.target,
        instance: state.instance,
        acknowledged: state.acknowledged,
        history_revision: state.history_revision,
        last_digest: state.last_digest,
        last_outcome: state.last_outcome,
    })
}

/// Remove what the database replaced, and what interruptions left: an
/// unpublished capture folder, or a temporary file of an atomic
/// replacement. Only the queue's owner writes here, and the database holds
/// the queue, so none of it is needed.
pub(super) fn remove(directory: &Path) -> Result<(), AppError> {
    for folder in [directory.to_owned(), directory.join("inbox-reports")] {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(AppError::io(error)),
        };
        for entry in entries {
            let entry = entry.map_err(AppError::io)?;
            let path = entry.path();
            let name = name(&path);
            let is_directory = entry.file_type().map_err(AppError::io)?.is_dir();
            let earlier = folder == directory
                && (name == STATE
                    || (name.starts_with("base-")
                        && Path::new(name)
                            .extension()
                            .is_some_and(|extension| extension.eq_ignore_ascii_case("json")))
                    || (is_directory
                        && (name.starts_with("job-") || name.starts_with(".capture-"))));
            if is_directory && earlier {
                durable::remove_directory(&path).map_err(AppError::io)?;
            } else if !is_directory && (earlier || name.starts_with(".tmp")) {
                durable::remove_file(&path).map_err(AppError::io)?;
            }
        }
    }
    Ok(())
}
