//! `mash insights install` and `mash insights uninstall`: the Mash Insights
//! runtime of the service on this computer, which is off until installed.
//! A service in containers has it as a container in a Compose profile of its
//! own, which these commands turn on and off (`containers`). A service
//! without containers gets it installed beside its other programs
//! (`native::insights`). Nothing else installs it.
use super::{Host, Runtime, SETTINGS, selection};
use crate::AppError;
use serde::Serialize;
use std::path::PathBuf;

mod containers;
#[cfg(all(test, unix))]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Installed for the first time.
    Installed,
    /// Replaced the runtime an earlier Mash release installed.
    Upgraded,
    /// Was recorded as installed and did not run; built again.
    Repaired,
    /// Installed for this release and running; nothing changed.
    Current,
    /// Uninstalled.
    Removed,
    /// There was nothing to uninstall.
    NotInstalled,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
#[schemars(rename = "InsightsRuntime")]
pub struct Response {
    pub(crate) outcome: Outcome,
    /// The Mash release the runtime belongs to.
    pub(crate) version: String,
    /// Where the runtime is; absent when none is installed here, and for a
    /// service in containers, whose runtime is a container.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) directory: Option<PathBuf>,
    /// The environment with its packages, the Python it runs on and `uv`,
    /// on disk; after an uninstall, what was freed. In containers the
    /// environment is the runtime's image, and the other two are 0.
    pub(crate) environment_bytes: u64,
    pub(crate) python_bytes: u64,
    pub(crate) uv_bytes: u64,
    /// Whether the running service was restarted to pick the change up.
    pub(crate) restarted: bool,
    pub(crate) elapsed_ms: u64,
}

impl Response {
    /// One that changed nothing and names no runtime, which the others
    /// start from: `Response { outcome, ..Response::included() }`.
    pub(super) fn included() -> Self {
        Self {
            outcome: Outcome::NotInstalled,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            directory: None,
            environment_bytes: 0,
            python_bytes: 0,
            uv_bytes: 0,
            restarted: false,
            elapsed_ms: 0,
        }
    }
}

/// What kind of service is set up here.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Service {
    NotSetUp,
    Containers,
    Native,
}

fn service(host: &Host) -> Service {
    match std::fs::read_to_string(host.directory.join(SETTINGS)) {
        Err(_) => Service::NotSetUp,
        Ok(settings) if selection::saved(&settings) == Some(Runtime::Native) => Service::Native,
        Ok(_) => Service::Containers,
    }
}

/// Install the runtime, or repair or upgrade the one there: turn it on in a
/// service in containers.
pub async fn install(host: &Host) -> Result<Response, AppError> {
    if let Some(reason) = host.platform.unsupported() {
        return Err(AppError::configuration(reason));
    }
    match service(host) {
        Service::NotSetUp => Err(AppError::configuration(
            "No Mash service is set up on this computer, and the Mash Insights runtime is installed into one. Run `mash services start` or `mash init` first, then `mash insights install`.",
        )),
        Service::Containers => containers::install(host).await,
        #[cfg(unix)]
        Service::Native => super::native::insights_install(host).await,
        #[cfg(not(unix))]
        Service::Native => Err(AppError::configuration(WITHOUT_CONTAINERS)),
    }
}

/// Remove the runtime, or turn it off in a service in containers. Saved
/// reports stay.
pub async fn uninstall(host: &Host) -> Result<Response, AppError> {
    match service(host) {
        Service::NotSetUp => Ok(Response::included()),
        Service::Containers => containers::uninstall(host).await,
        #[cfg(unix)]
        Service::Native => super::native::insights_uninstall(host).await,
        #[cfg(not(unix))]
        Service::Native => Err(AppError::configuration(WITHOUT_CONTAINERS)),
    }
}

#[cfg(not(unix))]
const WITHOUT_CONTAINERS: &str = "The Mash service on this computer is set to run without containers, which this system does not support. Nothing was changed.";

/// What to tell a client that needs the runtime when the service here,
/// which it uses, has none that `mash insights install` would add.
pub fn missing(host: &Host) -> Option<String> {
    match service(host) {
        Service::Containers if containers::off(host) => Some(
            "The Mash service on this computer has no Mash Insights runtime, which this needs. Run `mash insights install` (it downloads the runtime's container image), then try again.".to_owned(),
        ),
        _ if installable(host) => Some(format!(
            "The Mash service on this computer has no Mash Insights runtime, which this needs. Run `mash insights install` (it downloads {} and takes {} on disk), then try again.",
            super::sizes::INSIGHTS_DOWNLOAD,
            super::sizes::INSIGHTS_DISK
        )),
        _ => None,
    }
}

/// What `mash doctor` says about the runtime of a service without
/// containers here, and whether it is a warning: one that a start could not
/// rebuild for a new release. `None` when it is installed, or when the
/// service is not one of those.
pub fn note(host: &Host) -> Option<(&'static str, bool)> {
    #[cfg(unix)]
    if service(host) == Service::Native {
        return super::native::insights_note(host);
    }
    let _ = host;
    None
}

/// Whether `mash init`'s wizard should ask about installing the runtime:
/// it can be installed here, is not, and the question was not answered no.
pub fn offered(host: &Host) -> bool {
    installable(host) && !declined(host).exists()
}

/// Remember that the wizard's question was answered no.
pub fn decline(host: &Host) {
    let _ = crate::platform::write_private(&declined(host), "", 0o600);
}

/// Kept beside the service's settings; a later install does not need it.
fn declined(host: &Host) -> PathBuf {
    host.directory.join("insights-declined")
}

/// Whether the service set up here runs without containers, is one the
/// runtime is installed into with `mash insights install`, and has none
/// yet: what `mash init` offers to install. A service in containers is
/// not offered it, because the question states the download natively.
pub fn installable(host: &Host) -> bool {
    #[cfg(unix)]
    if service(host) == Service::Native {
        return super::native::insights_missing(host);
    }
    let _ = host;
    false
}
