//! Bounded authenticated validation and durable promotion of a staged candidate.
use super::super::layout::Layout;
use crate::{AppError, platform};
use mash_protocol::shared::{
    Freshness,
    server::deployment::{DeploymentGate, DeploymentPhase},
};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

mod readiness;
pub(crate) use readiness::{READINESS, entry as readiness_entry};

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Inspect,
    Probe,
    Activate,
}

impl Action {
    pub(crate) fn parse(value: &OsStr) -> Option<Self> {
        match value.to_str()? {
            "__service-inspect-deployment" => Some(Self::Inspect),
            "__service-probe-deployment" => Some(Self::Probe),
            "__service-activate-deployment" => Some(Self::Activate),
            _ => None,
        }
    }
}

#[derive(serde::Serialize)]
struct Report {
    revision: String,
    operation: String,
    phase: DeploymentPhase,
}

struct Context {
    path: PathBuf,
    receipt: DeploymentGate,
    probe: readiness::Probe,
    _lock: mash_model::file_lock::FileLock,
}

pub(crate) fn entry(action: Action, arguments: &[OsString]) -> i32 {
    let result = if let [directory, revision, operation] = arguments {
        match (revision.to_str(), operation.to_str()) {
            (Some(revision), Some(operation)) => tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .map_err(|_| AppError::internal("start deployment runtime"))
                .and_then(|runtime| {
                    runtime.block_on(run(action, Path::new(directory), revision, operation))
                }),
            _ => Err(AppError::usage("deployment identifiers must be UTF-8")),
        }
    } else {
        Err(AppError::usage(
            "internal deployment operation requires DIRECTORY REVISION OPERATION",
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

fn context(directory: &Path, revision: &str, operation: &str) -> Result<Context, AppError> {
    let layout = Layout::new(directory);
    let lock = platform::durable::lock(&layout.root.join("deployment.lock"))
        .map_err(AppError::io)?
        .ok_or_else(|| AppError::conflict("another deployment operation is in progress"))?;
    let path = layout.root.join("deployment/gate.json");
    let bytes = platform::durable::read(&path, 4096).map_err(AppError::io)?;
    let receipt: DeploymentGate = serde_json::from_slice(&bytes)
        .map_err(|_| AppError::configuration("invalid deployment admission receipt"))?;
    let hex = |value: &str, length| {
        value.len() == length
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    };
    if receipt.revision != revision
        || receipt.operation != operation
        || !hex(revision, 40)
        || !hex(operation, 32)
        || !hex(&receipt.probe_token, 64)
    {
        return Err(AppError::conflict(
            "deployment receipt does not match this operation",
        ));
    }
    Ok(Context {
        path,
        receipt,
        probe: readiness::Probe::load(directory)?,
        _lock: lock,
    })
}

async fn run(
    action: Action,
    directory: &Path,
    revision: &str,
    operation: &str,
) -> Result<Report, AppError> {
    let (directory, revision, operation) = (
        directory.to_owned(),
        revision.to_owned(),
        operation.to_owned(),
    );
    let mut context =
        tokio::task::spawn_blocking(move || context(&directory, &revision, &operation))
            .await
            .map_err(|_| AppError::internal("read deployment state"))??;
    let needs_probe = match action {
        Action::Inspect => false,
        Action::Probe => true,
        Action::Activate => context.receipt.phase == DeploymentPhase::Pending,
    };
    if needs_probe {
        probe(&context).await?;
    }
    if matches!(action, Action::Activate) && context.receipt.phase == DeploymentPhase::Pending {
        context = tokio::task::spawn_blocking(move || {
            context.receipt.phase = DeploymentPhase::Active;
            let bytes = serde_json::to_vec(&context.receipt)
                .map_err(|_| AppError::internal("serialize activation receipt"))?;
            platform::durable::replace(&context.path, &bytes).map_err(AppError::io)?;
            Ok::<_, AppError>(context)
        })
        .await
        .map_err(|_| AppError::internal("persist deployment activation"))??;
    }
    Ok(Report {
        revision: context.receipt.revision,
        operation: context.receipt.operation,
        phase: context.receipt.phase,
    })
}

async fn probe(context: &Context) -> Result<(), AppError> {
    context.probe.check(Some(&context.receipt)).await
}

/// Only fixed labels, enum states and booleans leave the bounded response.
/// Never include returned identifiers, manifests, history, credentials or URLs.
fn readiness_error(freshness: &Freshness, dense: bool) -> AppError {
    let node = freshness
        .nodes
        .iter()
        .find(|node| node.node_id == crate::NODE);
    let artifacts = node.and_then(|node| node.artifacts.as_ref());
    AppError::shared(format!(
        "candidate deployment artifacts are not ready: target={}/{}, \
         group_matches={}, node_present={}, metadata={:?}, lexical={:?}, dense={:?}, \
         dense_required={dense}, source_completeness={:?}, lexical_current={:?}, views_current={:?}",
        crate::GROUP,
        crate::NODE,
        freshness.group_id == crate::GROUP,
        node.is_some(),
        artifacts.map(|artifacts| artifacts.metadata),
        artifacts.map(|artifacts| artifacts.lexical),
        artifacts.map(|artifacts| artifacts.dense),
        node.and_then(|node| node.source_coverage.as_ref())
            .map(|coverage| coverage.completeness),
        node.map(|node| node.lexical_current),
        node.map(|node| node.views_current),
    ))
}

#[cfg(test)]
mod tests;
