//! The service `mash init` indexes into, checked before setup changes
//! anything. A configuration or a join string names one; without either it is
//! the service on this computer, which `init` starts when it is not running.
use serde::Serialize;
use std::time::Duration;

use super::{CONNECT_NOW, InitRequest, LocalService, Paths};
use crate::AppError;
use crate::config::SharedConfig;
use crate::core::host::{self, Host, StartOutcome};

/// How long a service on this computer has to say it is running.
const ANSWER: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    /// Set up and started for the first time.
    Installed,
    /// Moved to this release's images and started.
    Upgraded,
    /// Was set up and stopped; started.
    Started,
    /// Was answering; left as it was.
    AlreadyRunning,
}

/// What `init` did about the Mash service on this computer.
#[derive(Debug, Clone, Serialize)]
pub struct ServiceOutcome {
    pub(super) outcome: ServiceState,
    pub(super) url: String,
    /// How long starting it took, downloads included; absent when it was
    /// already running.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) elapsed_ms: Option<u64>,
}

impl ServiceOutcome {
    /// What happened, for a person to read.
    pub(super) fn sentence(&self) -> String {
        let done = match self.outcome {
            ServiceState::Installed => "Set up and started the Mash service on this computer",
            ServiceState::Upgraded => "Upgraded and started the Mash service on this computer",
            ServiceState::Started => "Started the Mash service on this computer",
            ServiceState::AlreadyRunning => "The Mash service on this computer was already running",
        };
        let took = self.elapsed_ms.map_or_else(String::new, |elapsed| {
            let seconds = elapsed / 1000;
            if seconds < 60 {
                format!(" in {seconds} s")
            } else {
                format!(" in {} min {} s", seconds / 60, seconds % 60)
            }
        });
        format!("{done}{took}: {}.", self.url)
    }

    /// Where the service answers.
    pub const fn url(&self) -> &String {
        &self.url
    }
}

/// The service `mash services start` set up on this computer, when it has.
pub(super) fn local_service() -> Option<SharedConfig> {
    crate::core::host()
        .ok()
        .and_then(|host| host::local_connection(&host))
}

/// Make sure the Mash service on this computer is running: leave one that
/// answers alone, and otherwise set it up or start it as `mash services
/// start` does. With no container runtime this fails before writing anything.
pub async fn ensure_local_service() -> Result<ServiceOutcome, AppError> {
    ensure(&crate::core::host()?, |server| async move {
        matches!(
            tokio::time::timeout(ANSWER, crate::shared::freshness(&server)).await,
            Ok(Ok(_))
        )
    })
    .await
}

async fn ensure<Answer>(
    host: &Host,
    answers: impl FnOnce(SharedConfig) -> Answer,
) -> Result<ServiceOutcome, AppError>
where
    Answer: Future<Output = bool>,
{
    if let Some(local) = host::local_connection(host) {
        let url = local.api_url.clone();
        if answers(local).await {
            return Ok(ServiceOutcome {
                outcome: ServiceState::AlreadyRunning,
                url,
                elapsed_ms: None,
            });
        }
    }
    let started = host::start_from(host, "mash init").await?;
    Ok(ServiceOutcome {
        outcome: match started.outcome {
            StartOutcome::Installed => ServiceState::Installed,
            StartOutcome::Upgraded => ServiceState::Upgraded,
            StartOutcome::Started => ServiceState::Started,
        },
        url: started.url,
        elapsed_ms: Some(started.elapsed_ms),
    })
}

/// Whether `init` may start the service on this computer: only to index,
/// only when asked to, and never beside a join string or a configuration
/// that names a service elsewhere.
const fn starts_service(request: &InitRequest, elsewhere: bool) -> bool {
    request.index
        && matches!(request.local_service, LocalService::Start)
        && request.join.is_none()
        && !elsewhere
}

/// Whether the configuration names a service other than the one set up on
/// this computer, which `init` must never start a second one beside.
fn elsewhere(configured: Option<&SharedConfig>, local: Option<&SharedConfig>) -> bool {
    configured
        .is_some_and(|configured| local.is_none_or(|local| local.api_url != configured.api_url))
}

/// Verify the service before saving setup or connecting agents, starting the
/// one on this computer when nothing names another. Join strings are checked
/// separately before their credential is redeemed.
pub(super) async fn preflight(
    paths: &Paths,
    request: &InitRequest,
) -> Result<Option<ServiceOutcome>, AppError> {
    if !request.index || request.join.is_some() {
        return Ok(None);
    }
    let configured = if let Some(plan) = &request.plan {
        plan.choices.shared.clone()
    } else {
        let config_path = paths.config.clone();
        // `--force` replaces a configuration this version cannot read, so
        // only a kept one has to load here.
        let force = request.force;
        crate::blocking(move || match crate::config::load(config_path.as_deref()) {
            Ok(current) => Ok(current.shared),
            Err(_) if force => Ok(None),
            Err(error) => Err(error),
        })
        .await?
    };
    let nothing = |mut error: AppError| {
        error.error.message = format!(
            "`mash init` changed nothing. {CONNECT_NOW} {}",
            error.error.message
        );
        error
    };
    let mut service = None;
    let local = local_service();
    let server = if starts_service(request, elsewhere(configured.as_ref(), local.as_ref())) {
        // A runtime that is missing is found before anything is written. A
        // start that fails later leaves the service's own files, which the
        // next start reuses, and still no settings or agent connections.
        let started = ensure_local_service().await.map_err(|mut error| {
            if error.error.kind == crate::ErrorKind::Configuration {
                return nothing(error);
            }
            error.error.message = format!(
                "`mash init` saved no settings and connected no agents. {}",
                error.error.message
            );
            error
        })?;
        service = Some(started);
        local_service()
    } else {
        // A first setup with no connection uses the service `mash services
        // start` runs on this computer, as the saved configuration then will.
        configured.or(local)
    };
    let checked = match server {
        Some(server) => crate::shared::freshness(&server).await.map(|_| ()),
        None => Err(AppError::configuration(
            "No Mash service is set up, and --no-services keeps `mash init` from starting one. Run `mash init` without it, or `mash services start`, to run one on this computer. To use a server elsewhere, choose Connect to an existing server in Mash Setup. See https://ragabond.ai/installation/",
        )),
    };
    checked.map(|()| service).map_err(nothing)
}

#[cfg(test)]
mod tests;
