//! Persistent native deployment admission, staged only after a complete stop.
use super::super::{
    layout::Layout,
    state::{Phase, State},
};
use crate::{AppError, platform};
use mash_protocol::shared::server::deployment::{DeploymentGate, DeploymentPhase};
use std::{ffi::OsString, path::Path};

pub(crate) const STAGE: &str = "__service-stage-deployment";

pub(crate) fn arguments(layout: &Layout) -> Result<Vec<OsString>, AppError> {
    let directory = layout.root.join("deployment");
    match std::fs::symlink_metadata(&directory) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Ok(metadata) if metadata.is_dir() => Ok(vec![
            "--deployment-gate".into(),
            directory.join("gate.json").into(),
        ]),
        _ => Err(AppError::configuration(
            "invalid native deployment directory",
        )),
    }
}

/// Called after taking the owner's lifetime lock. A plan prepared before
/// staging cannot retain an ungated server launch after staging completes.
pub(crate) fn bind(plan: &mut super::super::owner::Plan) -> Result<(), AppError> {
    let current = arguments(&plan.layout)?;
    for launch in &mut plan.launches {
        if launch.child != super::super::state::Child::Server {
            continue;
        }
        if let Some(position) = launch
            .arguments
            .iter()
            .position(|arg| arg == "--deployment-gate")
        {
            if position + 1 >= launch.arguments.len() {
                return Err(AppError::internal(
                    "native launch has an incomplete deployment gate",
                ));
            }
            launch.arguments.drain(position..=position + 1);
        }
        launch.arguments.extend(current.clone());
    }
    Ok(())
}

#[derive(serde::Serialize)]
struct Staged {
    revision: String,
    operation: String,
    phase: DeploymentPhase,
}

pub(crate) fn entry(arguments: &[OsString]) -> i32 {
    let result = if let [directory, revision, operation] = arguments {
        match (revision.to_str(), operation.to_str()) {
            (Some(revision), Some(operation)) => stage(Path::new(directory), revision, operation),
            _ => Err(AppError::usage("deployment identifiers must be UTF-8")),
        }
    } else {
        Err(AppError::usage(
            "internal deployment stage requires DIRECTORY REVISION OPERATION",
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

fn stage(directory: &Path, revision: &str, operation: &str) -> Result<Staged, AppError> {
    let hex = |value: &str, length| {
        value.len() == length
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    };
    if !hex(revision, 40) || !hex(operation, 32) {
        return Err(AppError::usage(
            "deployment requires a full revision and 32-hex operation ID",
        ));
    }
    let layout = Layout::new(directory);
    let settings =
        std::fs::read_to_string(directory.join(crate::SETTINGS)).map_err(AppError::io)?;
    if crate::files::setting(&settings, "MASH_RUNTIME") != Some("native") {
        return Err(AppError::configuration(
            "deployment stage requires a native service",
        ));
    }
    let _start = crate::native::start_lock(&layout)?;
    let _deployment = platform::durable::lock(&layout.root.join("deployment.lock"))
        .map_err(AppError::io)?
        .ok_or_else(|| AppError::conflict("another deployment operation is in progress"))?;
    let owner = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(layout.lock())
        .map_err(AppError::io)?;
    let _lock = mash_model::file_lock::FileLock::try_exclusive(owner)
        .map_err(AppError::io)?
        .ok_or_else(|| AppError::conflict("stop the native owner before staging deployment"))?;
    let bytes = platform::durable::read(&layout.state(), 64 * 1024).map_err(AppError::io)?;
    let state: State = serde_json::from_slice(&bytes)
        .map_err(|_| AppError::configuration("native stop state is invalid"))?;
    if platform::daemon::alive(state.pid)
        || state.children.is_empty()
        || state
            .children
            .iter()
            .any(|child| child.phase != Phase::Stopped || child.pid.is_some())
    {
        return Err(AppError::conflict(
            "native owner and every child must be stopped before deployment",
        ));
    }
    let gate_directory = layout.root.join("deployment");
    let gate_path = gate_directory.join("gate.json");
    if !arguments(&layout)?.is_empty() {
        let bytes = platform::durable::read(&gate_path, 4096).map_err(AppError::io)?;
        let previous: DeploymentGate = serde_json::from_slice(&bytes)
            .map_err(|_| AppError::configuration("previous deployment receipt is invalid"))?;
        if previous.phase != DeploymentPhase::Active || previous.operation == operation {
            return Err(AppError::conflict(
                "resolve the earlier deployment before staging another",
            ));
        }
    }
    let mut random = [0_u8; 32];
    getrandom::fill(&mut random)
        .map_err(|_| AppError::internal("generate deployment probe token"))?;
    let token = hex::encode(random);
    // The directory is the persistent opt-in. If the receipt write fails,
    // future owners still pass its path and the server fails closed.
    platform::durable::directory(&gate_directory).map_err(AppError::io)?;
    platform::sync_directory(&layout.root).map_err(AppError::io)?;
    let receipt = DeploymentGate {
        revision: revision.to_owned(),
        operation: operation.to_owned(),
        probe_token: token,
        phase: DeploymentPhase::Pending,
    };
    let bytes = serde_json::to_vec(&receipt)
        .map_err(|_| AppError::internal("serialize deployment receipt"))?;
    platform::durable::replace(&gate_path, &bytes).map_err(AppError::io)?;
    Ok(Staged {
        revision: receipt.revision,
        operation: receipt.operation,
        phase: receipt.phase,
    })
}

#[cfg(test)]
mod tests;
