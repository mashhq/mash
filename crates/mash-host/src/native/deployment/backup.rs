//! Private verified cold copy of the complete stopped native service.
use super::stopped::Stopped;
use crate::{AppError, platform};
use mash_protocol::shared::server::deployment::{DeploymentGate, DeploymentPhase};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub(crate) const BACKUP: &str = "__service-backup-deployment";
pub(super) const SKIP: [&str; 3] = [
    "native/start.lock",
    "native/owner.lock",
    "native/deployment.lock",
];

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Copying,
    Ready,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    format: u8,
    service: PathBuf,
    previous_revision: String,
    candidate_revision: String,
    operation: String,
    phase: Phase,
    bytes: u64,
    entries: u64,
    digest: Option<String>,
    release: super::release_copy::Release,
}

pub(crate) fn entry(arguments: &[OsString]) -> i32 {
    let result = if let [
        service,
        job,
        previous_program,
        previous,
        candidate,
        operation,
    ] = arguments
    {
        match (previous.to_str(), candidate.to_str(), operation.to_str()) {
            (Some(previous), Some(candidate), Some(operation)) => backup(
                Path::new(service),
                Path::new(job),
                Path::new(previous_program),
                previous,
                candidate,
                operation,
            ),
            _ => Err(AppError::usage("deployment identifiers must be UTF-8")),
        }
    } else {
        Err(AppError::usage(
            "internal deployment backup requires DIRECTORY NEW_JOB PREVIOUS_MASH PREVIOUS_REVISION CANDIDATE_REVISION OPERATION",
        ))
    };
    match result {
        Ok(report) => {
            mash_model::output::write_json(&mut std::io::stdout(), &report).map_or(1, |()| 0)
        }
        Err(mut error) => {
            error.error.retryable = false;
            let _ = mash_model::output::write_json(&mut std::io::stderr(), &error);
            error.code
        }
    }
}

fn backup(
    service: &Path,
    job: &Path,
    previous_program: &Path,
    previous: &str,
    candidate: &str,
    operation: &str,
) -> Result<Receipt, AppError> {
    let hex = |value: &str, length| {
        value.len() == length
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    };
    if !hex(previous, 40) || !hex(candidate, 40) || !hex(operation, 32) {
        return Err(AppError::usage(
            "backup requires full revisions and a 32-hex operation ID",
        ));
    }
    let service = service.canonicalize().map_err(AppError::io)?;
    let parent = job
        .parent()
        .ok_or_else(|| AppError::usage("backup job requires a parent directory"))?
        .canonicalize()
        .map_err(AppError::io)?;
    let name = job
        .file_name()
        .ok_or_else(|| AppError::usage("backup job requires a name"))?;
    let job = parent.join(name);
    if job.starts_with(&service) {
        return Err(AppError::usage("backup job must be outside the service"));
    }
    let _stopped = Stopped::acquire(&service)?;
    let release = super::release_copy::Release::inspect(previous_program)?;
    if !std::fs::symlink_metadata(service.join("native"))
        .map_err(AppError::io)?
        .is_dir()
        || !std::fs::symlink_metadata(service.join(crate::SETTINGS))
            .map_err(AppError::io)?
            .is_file()
    {
        return Err(AppError::configuration(
            "native backup requires owned service files and directories",
        ));
    }
    platform::snapshot::contained_links(&service.join("native/data")).map_err(AppError::io)?;
    let gate = service.join("native/deployment/gate.json");
    if service
        .join("native/deployment")
        .try_exists()
        .map_err(AppError::io)?
    {
        let bytes = platform::durable::read(&gate, 4096).map_err(AppError::io)?;
        let gate: DeploymentGate = serde_json::from_slice(&bytes)
            .map_err(|_| AppError::configuration("previous deployment receipt is invalid"))?;
        if gate.phase != DeploymentPhase::Active || gate.revision != previous {
            return Err(AppError::conflict(
                "backup requires the previous committed deployment",
            ));
        }
    }
    let skip = SKIP.map(Path::new);
    let bytes = platform::snapshot::measure(&service, &skip).map_err(AppError::io)?;
    let required = bytes
        .checked_add(release.bytes())
        .ok_or_else(|| AppError::configuration("backup size overflow"))?
        .checked_add(64 * 1024 * 1024)
        .ok_or_else(|| AppError::configuration("backup size overflow"))?;
    if platform::available_space(&parent).map_err(AppError::io)? < required {
        return Err(AppError::configuration(
            "insufficient disk space for the cold service backup",
        ));
    }
    // Keep partial jobs and their receipt for inspection. Never reuse a job.
    let _output = platform::durable::OutputDirectory::create(&job)
        .map_err(AppError::io)?
        .keep();
    platform::sync_directory(&parent).map_err(AppError::io)?;
    let mut receipt = Receipt {
        format: 2,
        service: service.clone(),
        previous_revision: previous.to_owned(),
        candidate_revision: candidate.to_owned(),
        operation: operation.to_owned(),
        phase: Phase::Copying,
        bytes,
        entries: 0,
        digest: None,
        release,
    };
    write(&job, &receipt)?;
    receipt.release.capture(&job)?;
    let tree = job.join("service");
    let copied = platform::snapshot::copy(&service, &tree, &skip).map_err(AppError::io)?;
    let verified = platform::snapshot::inspect(&tree, &skip).map_err(AppError::io)?;
    if copied != verified || copied.bytes != bytes {
        return Err(AppError::configuration(
            "cold service backup verification failed",
        ));
    }
    receipt.phase = Phase::Ready;
    receipt.entries = copied.entries;
    receipt.digest = Some(copied.digest);
    write(&job, &receipt)?;
    Ok(receipt)
}

fn write(job: &Path, receipt: &Receipt) -> Result<(), AppError> {
    let bytes =
        serde_json::to_vec(receipt).map_err(|_| AppError::internal("serialize backup receipt"))?;
    platform::durable::replace(&job.join("backup.json"), &bytes).map_err(AppError::io)
}

pub(super) fn verified(
    job: &Path,
    service: &Path,
    previous: &str,
    candidate: &str,
    operation: &str,
) -> Result<Verified, AppError> {
    let bytes = platform::durable::read(&job.join("backup.json"), 8192).map_err(AppError::io)?;
    let receipt: Receipt = serde_json::from_slice(&bytes)
        .map_err(|_| AppError::configuration("invalid cold backup receipt"))?;
    if receipt.format != 2
        || !matches!(receipt.phase, Phase::Ready)
        || receipt.service != service
        || receipt.previous_revision != previous
        || receipt.candidate_revision != candidate
        || receipt.operation != operation
    {
        return Err(AppError::conflict(
            "cold backup does not match this deployment",
        ));
    }
    let inventory = platform::snapshot::inspect(&job.join("service"), &SKIP.map(Path::new))
        .map_err(AppError::io)?;
    if receipt.bytes != inventory.bytes
        || receipt.entries != inventory.entries
        || receipt.digest.as_deref() != Some(inventory.digest.as_str())
    {
        return Err(AppError::configuration(
            "cold backup inventory does not match its receipt",
        ));
    }
    receipt.release.verify(job)?;
    Ok(Verified {
        inventory,
        release: receipt.release,
    })
}

pub(super) struct Verified {
    pub(super) inventory: platform::snapshot::Inventory,
    pub(super) release: super::release_copy::Release,
}

#[cfg(test)]
pub(super) mod tests;
