//! One authenticated, read-only readiness check, before stopping an old service
//! or before admitting a candidate. Only the candidate needs gate proof.
use super::{AppError, DeploymentGate, Freshness, readiness_error};
use crate::{files::setting, native::search::Search};
use mash_search::views::readiness::State;
use std::{ffi::OsString, path::Path, time::Duration};

pub(crate) const READINESS: &str = "__service-check-readiness";

pub(super) struct Probe {
    url: String,
    token: String,
    dense: bool,
}

impl Probe {
    pub(super) fn load(directory: &Path) -> Result<Self, AppError> {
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
        Ok(Self {
            url: format!(
                "http://{}/v1/freshness",
                std::net::SocketAddr::new(address, port)
            ),
            token: get(crate::TOKEN)?.to_owned(),
            dense: !matches!(Search::from_settings(&settings)?, Search::Words),
        })
    }

    pub(super) async fn check(&self, receipt: Option<&DeploymentGate>) -> Result<(), AppError> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| AppError::shared("configure deployment probe"))?;
        let request = client.get(&self.url);
        let request = if receipt.is_some() {
            mash_protocol::shared::client::window::stamp(request)
        } else {
            // The service upgrades first. Its previous release may still
            // speak one protocol behind this candidate; freshness is a read
            // whose shape remains compatible throughout that window.
            request
                .header(
                    mash_model::service_protocol::PROTOCOL_HEADER,
                    mash_model::service_protocol::OLDEST_CLIENT,
                )
                .header(
                    mash_model::service_protocol::VERSION_HEADER,
                    mash_protocol::shared::client::window::VERSION,
                )
        };
        let mut request = request
            .bearer_auth(&self.token)
            .header("x-mash-group", crate::GROUP)
            .header("x-mash-node", crate::NODE);
        if let Some(receipt) = receipt {
            let mut proof = reqwest::header::HeaderValue::from_str(&receipt.probe_token)
                .map_err(|_| AppError::configuration("invalid deployment probe token"))?;
            proof.set_sensitive(true);
            request = request.header("x-mash-deployment-probe", proof);
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| AppError::shared("deployment readiness probe did not answer"))?;
        if !response.status().is_success()
            || receipt.is_some_and(|receipt| {
                response
                    .headers()
                    .get("x-mash-deployment-revision")
                    .and_then(|v| v.to_str().ok())
                    != Some(receipt.revision.as_str())
                    || response
                        .headers()
                        .get("x-mash-deployment-operation")
                        .and_then(|v| v.to_str().ok())
                        != Some(receipt.operation.as_str())
            })
        {
            return Err(AppError::shared(
                "deployment readiness identity or authentication failed",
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
                            && if self.dense {
                                artifacts.dense == State::Ready
                            } else {
                                matches!(artifacts.dense, State::Ready | State::Disabled)
                            }
                    })
            });
        if !ready {
            return Err(readiness_error(&freshness, self.dense));
        }
        Ok(())
    }
}

#[derive(serde::Serialize)]
pub(super) struct Report {
    ready: bool,
    group: &'static str,
    node: &'static str,
}

pub(super) async fn run(directory: &Path) -> Result<Report, AppError> {
    let directory = directory.to_owned();
    let probe = tokio::task::spawn_blocking(move || Probe::load(&directory))
        .await
        .map_err(|_| AppError::internal("read native readiness settings"))??;
    probe.check(None).await?;
    Ok(Report {
        ready: true,
        group: crate::GROUP,
        node: crate::NODE,
    })
}

pub(crate) fn entry(arguments: &[OsString]) -> i32 {
    let result = if let [directory] = arguments {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|_| AppError::internal("start readiness runtime"))
            .and_then(|runtime| runtime.block_on(run(Path::new(directory))))
    } else {
        Err(AppError::usage(
            "internal readiness check requires DIRECTORY",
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
