//! Restore only an uncommitted candidate; retain a durable startup interlock.
use super::{backup, stopped::Stopped};
use crate::{AppError, platform};
use mash_protocol::shared::server::deployment::{DeploymentGate, DeploymentPhase};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub(crate) const RESTORE: &str = "__service-restore-deployment";
pub(crate) const FINALIZE: &str = "__service-finalize-rollback";
const BLOCKER: &str = "restore.json";

/// Even a malformed or dangling blocker must refuse startup. Never infer that
/// a failed restore is complete from a restored settings or deployment file.
pub(crate) fn unblocked(layout: &super::super::layout::Layout) -> Result<(), AppError> {
    match std::fs::symlink_metadata(layout.root.join(BLOCKER)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(AppError::io(error)),
        Ok(_) => Err(AppError::conflict(
            "native service rollback must be finalized before startup",
        )),
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Restoring,
    Restored,
    Finalized,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    format: u8,
    job: PathBuf,
    previous_revision: String,
    candidate_revision: String,
    operation: String,
    phase: Phase,
}

pub(crate) fn entry(arguments: &[OsString], finalizing: bool) -> i32 {
    let run = if finalizing { finalize } else { restore };
    let result = if let [service, job, previous, candidate, operation] = arguments {
        match (previous.to_str(), candidate.to_str(), operation.to_str()) {
            (Some(previous), Some(candidate), Some(operation)) => run(
                Path::new(service),
                Path::new(job),
                previous,
                candidate,
                operation,
            ),
            _ => Err(AppError::usage("deployment identifiers must be UTF-8")),
        }
    } else {
        Err(AppError::usage(if finalizing {
            "internal rollback finalization requires DIRECTORY JOB PREVIOUS_REVISION CANDIDATE_REVISION OPERATION"
        } else {
            "internal deployment restore requires DIRECTORY JOB PREVIOUS_REVISION CANDIDATE_REVISION OPERATION"
        }))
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

fn restore(
    service: &Path,
    job: &Path,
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
            "restore requires full revisions and a 32-hex operation ID",
        ));
    }
    let service = service.canonicalize().map_err(AppError::io)?;
    let job = job.canonicalize().map_err(AppError::io)?;
    if job.starts_with(&service) || service.starts_with(&job) {
        return Err(AppError::usage("restore job must be outside the service"));
    }
    let _stopped = Stopped::acquire(&service)?;
    let layout = super::super::layout::Layout::new(&service);
    unblocked(&layout)?;
    let bytes = platform::durable::read(&layout.root.join("deployment/gate.json"), 4096)
        .map_err(AppError::io)?;
    let gate: DeploymentGate = serde_json::from_slice(&bytes)
        .map_err(|_| AppError::configuration("invalid candidate deployment receipt"))?;
    if gate.phase != DeploymentPhase::Pending
        || gate.revision != candidate
        || gate.operation != operation
    {
        return Err(AppError::conflict(
            "restore requires the matching uncommitted candidate",
        ));
    }
    let verified = backup::verified(&job, &service, previous, candidate, operation)?;
    let mut receipt = Receipt {
        format: 1,
        job: job.clone(),
        previous_revision: previous.to_owned(),
        candidate_revision: candidate.to_owned(),
        operation: operation.to_owned(),
        phase: Phase::Restoring,
    };
    write(&layout.root, &receipt)?;
    let keep = [
        Path::new(backup::SKIP[0]),
        Path::new(backup::SKIP[1]),
        Path::new(backup::SKIP[2]),
        Path::new("native/restore.json"),
    ];
    platform::snapshot::restore(&job.join("service"), &service, &keep, &verified.inventory)
        .map_err(AppError::io)?;
    receipt.phase = Phase::Restored;
    write(&layout.root, &receipt)?;
    // The controller must put the previous Mash executables back before a
    // separate finalization can remove this blocker. Never start here.
    Ok(receipt)
}

fn write(native: &Path, receipt: &Receipt) -> Result<(), AppError> {
    let bytes =
        serde_json::to_vec(receipt).map_err(|_| AppError::internal("serialize restore receipt"))?;
    platform::durable::replace(&native.join(BLOCKER), &bytes).map_err(AppError::io)
}

fn finalize(
    service: &Path,
    job: &Path,
    previous: &str,
    candidate: &str,
    operation: &str,
) -> Result<Receipt, AppError> {
    let service = service.canonicalize().map_err(AppError::io)?;
    let job = job.canonicalize().map_err(AppError::io)?;
    let _stopped = Stopped::after_restore(&service)?;
    let blocker = service.join("native").join(BLOCKER);
    let bytes = platform::durable::read(&blocker, 8192).map_err(AppError::io)?;
    let mut receipt: Receipt = serde_json::from_slice(&bytes)
        .map_err(|_| AppError::configuration("invalid rollback receipt"))?;
    if receipt.format != 1
        || !matches!(receipt.phase, Phase::Restored)
        || receipt.job != job
        || receipt.previous_revision != previous
        || receipt.candidate_revision != candidate
        || receipt.operation != operation
    {
        return Err(AppError::conflict(
            "rollback is not a verified restoration of this deployment",
        ));
    }
    let verified = backup::verified(&job, &service, previous, candidate, operation)?;
    verified.release.installed(&job)?;
    let keep = [
        Path::new(backup::SKIP[0]),
        Path::new(backup::SKIP[1]),
        Path::new(backup::SKIP[2]),
        Path::new("native/restore.json"),
    ];
    if platform::snapshot::inspect(&service, &keep).map_err(AppError::io)? != verified.inventory {
        return Err(AppError::conflict(
            "restored service changed before rollback finalization",
        ));
    }
    platform::durable::remove_file(&blocker).map_err(AppError::io)?;
    receipt.phase = Phase::Finalized;
    Ok(receipt)
}

#[cfg(test)]
mod tests;
