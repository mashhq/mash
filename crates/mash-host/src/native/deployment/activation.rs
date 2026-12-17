//! Bounded authenticated validation and durable promotion of a staged candidate.
use super::super::{layout::Layout, search::Search};
use crate::{AppError, files::setting, platform};
use mash_protocol::shared::{
    Freshness,
    server::deployment::{DeploymentGate, DeploymentPhase},
};
use mash_search::views::readiness::State;
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    time::Duration,
};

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
    url: String,
    token: String,
    dense: bool,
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
    let settings =
        std::fs::read_to_string(directory.join(crate::SETTINGS)).map_err(AppError::io)?;
    let get = |name| {
        setting(&settings, name)
            .ok_or_else(|| AppError::configuration("native deployment settings are incomplete"))
    };
    if get("MASH_RUNTIME")? != "native" {
        return Err(AppError::configuration(
            "deployment operation requires a native service",
        ));
    }
    let mut address: std::net::IpAddr = get("MASH_BIND_ADDRESS")?
        .parse()
        .map_err(|_| AppError::configuration("invalid native service address"))?;
    if address.is_unspecified() {
        address = if address.is_ipv4() {
            std::net::Ipv4Addr::LOCALHOST.into()
        } else {
            std::net::Ipv6Addr::LOCALHOST.into()
        };
    }
    let port = get("MASH_PORT")?
        .parse()
        .map_err(|_| AppError::configuration("invalid native service port"))?;
    let url = format!(
        "http://{}/v1/freshness",
        std::net::SocketAddr::new(address, port)
    );
    Ok(Context {
        path,
        receipt,
        url,
        token: get(crate::TOKEN)?.to_owned(),
        dense: !matches!(Search::from_settings(&settings)?, Search::Words),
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
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| AppError::shared("configure deployment probe"))?;
    let mut probe_token = reqwest::header::HeaderValue::from_str(&context.receipt.probe_token)
        .map_err(|_| AppError::configuration("invalid deployment probe token"))?;
    probe_token.set_sensitive(true);
    let mut response = mash_protocol::shared::client::window::stamp(client.get(&context.url))
        .bearer_auth(&context.token)
        .header("x-mash-deployment-probe", probe_token)
        .header("x-mash-group", crate::GROUP)
        .header("x-mash-node", crate::NODE)
        .send()
        .await
        .map_err(|_| AppError::shared("candidate deployment probe did not answer"))?;
    if !response.status().is_success()
        || response
            .headers()
            .get("x-mash-deployment-revision")
            .and_then(|v| v.to_str().ok())
            != Some(context.receipt.revision.as_str())
        || response
            .headers()
            .get("x-mash-deployment-operation")
            .and_then(|v| v.to_str().ok())
            != Some(context.receipt.operation.as_str())
    {
        return Err(AppError::shared(
            "candidate deployment identity or authentication failed",
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| AppError::shared("read deployment probe"))?
    {
        if chunk.len() > (1024 * 1024_usize).saturating_sub(bytes.len()) {
            return Err(AppError::shared("deployment probe exceeds its byte limit"));
        }
        bytes.extend_from_slice(&chunk);
    }
    let freshness: Freshness = serde_json::from_slice(&bytes)
        .map_err(|_| AppError::shared("invalid deployment probe response"))?;
    let ready = freshness.group_id == crate::GROUP
        && freshness.nodes.iter().any(|node| {
            node.node_id == crate::NODE
                && node.artifacts.as_ref().is_some_and(|artifacts| {
                    artifacts.metadata == State::Ready
                        && artifacts.lexical == State::Ready
                        && if context.dense {
                            artifacts.dense == State::Ready
                        } else {
                            matches!(artifacts.dense, State::Ready | State::Disabled)
                        }
                })
        });
    if !ready {
        return Err(AppError::shared(
            "candidate deployment artifacts are not ready",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
