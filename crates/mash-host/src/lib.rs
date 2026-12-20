//! `mash services start` and `mash services stop`: the Mash service on this computer. `start`
//! writes the service's Compose files into Mash's own directory, generates
//! its credentials once, and has Docker or Podman run the stack: the Mash
//! server, `PostgreSQL` and Qdrant.
//! The images are the ones published with this release, so upgrading `mash` and
//! running `start` again upgrades the service. `stop` stops the containers.
//! Neither ever deletes data: the history lives in the stack's named volumes.
//!
//! The files are the ones in `deployment/compose`, built into this program,
//! so the client and the service it starts always belong together.
//!
//! On Linux and Apple-silicon macOS a new service runs without containers
//! instead (`native`): the same server, `PostgreSQL` and Qdrant as ordinary
//! processes of this user. A service keeps the runtime it was set up with
//! (`selection`).
//!
//! An internal crate: its public items are what the rest of the workspace may
//! use, not a supported API.
#[cfg(any(unix, test))]
use mash_model::ErrorKind;
use mash_model::{Action, AppError, platform, redaction};
#[cfg(unix)]
use mash_protocol::shared;
use mash_search::{blocking, config, views};

use serde::Serialize;
use std::{ffi::OsString, path::PathBuf};

mod annotation;
mod containers;
mod files;
#[cfg(unix)]
pub mod native;
mod progress;
mod runtime;
mod selection;
pub mod service;
pub mod sizes;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod wsl;
pub use annotation::NodeAssistant;
#[cfg(all(test, unix))]
use containers::NEW_DATABASE;
#[cfg(all(test, unix))]
use files::SECRETS;
#[cfg(all(test, unix))]
use files::VERSION_FILE;
#[cfg(all(test, unix))]
use files::prepare;
use files::{SETTINGS, setting};
pub use runtime::Choice;
pub use runtime::Runtime;
pub use selection::Platform;
use selection::Selected;

/// The machine the starter `server.toml` authorizes, and where its token goes.
const GROUP: &str = "personal";
const NODE: &str = "desktop";
pub const TOKEN: &str = "MASH_NODE_TOKEN";

/// Where the service's files live and where a container runtime is looked for.
pub struct Host {
    pub directory: PathBuf,
    /// The PATH value searched for `docker` and `podman`.
    pub path: OsString,
    /// Where this machine's saved tokens are kept.
    pub tokens: PathBuf,
    /// The port a service set up for the first time listens on.
    pub first_port: fn() -> u16,
    /// The system, which decides whether a service can run without containers.
    pub platform: Platform,
    /// `MASH_RUNTIME` in the environment: the runtime for a service that is
    /// not set up yet, when `--runtime` names none.
    pub preferred: Option<String>,
    /// Whether a service without containers may be registered with the
    /// user's service manager. `MASH_SERVICE_SUPERVISOR=none` says not to.
    pub supervisor: bool,
    /// `MASH_SERVICE_NAME`: the name that registration uses, in place of one
    /// made from the service's directory.
    pub service_name: Option<String>,
    /// The `mash` that runs as the owner of a service without containers.
    pub owner_program: PathBuf,
    /// The `mash-server` such a service runs.
    pub server_program: PathBuf,
    /// The node's assistant, which the service here sends every model
    /// request to and, with `annotate = true`, annotates with; read when the
    /// service's files are written.
    pub annotation: fn() -> Option<NodeAssistant>,
}

const PORT: u16 = 8787;

/// The usual port, or the next of the nine after it that nothing on this
/// computer listens on: another program there would otherwise stop the first
/// start. A later start keeps whatever the settings file then says.
fn free_port() -> u16 {
    (PORT..PORT + 10)
        .find(|port| std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, *port)).is_ok())
        .unwrap_or(PORT)
}

impl Host {
    pub fn system() -> Result<Self, AppError> {
        let home = crate::platform::mash_home()
            .ok_or_else(|| AppError::configuration("cannot find the home directory"))?;
        let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        Ok(Self {
            directory: home.join("service"),
            path: std::env::var_os("PATH").unwrap_or_default(),
            tokens: home.join("node.env"),
            first_port: free_port,
            platform: Platform::host(),
            preferred: set(selection::RUNTIME),
            supervisor: set("MASH_SERVICE_SUPERVISOR").is_none_or(|value| value != "none"),
            service_name: set("MASH_SERVICE_NAME"),
            owner_program: crate::platform::launcher::stable_executable(
                env!("CARGO_PKG_VERSION"),
                mash_model::build::revision(),
            )
            .unwrap_or_else(|_| "mash".into()),
            server_program: Self::server_program().unwrap_or_else(|| "mash-server".into()),
            annotation: NodeAssistant::configured,
        })
    }

    /// The `mash-server` beside the running program: releases ship the two
    /// together.
    pub fn server_program() -> Option<PathBuf> {
        let name = format!("mash-server{}", std::env::consts::EXE_SUFFIX);
        Some(std::env::current_exe().ok()?.parent()?.join(name))
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum StartOutcome {
    /// Credentials were generated and the service started for the first time.
    Installed,
    /// The service moved to this release's images; credentials and data kept.
    Upgraded,
    /// The service was already set up for this release and is running.
    Started,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct StartResponse {
    pub outcome: StartOutcome,
    /// The release whose images the service runs.
    pub version: String,
    pub runtime: Runtime,
    /// Where the service answers, and the machine it knows this computer as.
    pub url: String,
    pub group_id: String,
    pub node_id: String,
    /// The variable name this machine's token is saved under.
    pub token_env: String,
    /// The service's files and credentials. The history of a service in
    /// containers is in the container runtime's volumes, not here; that of
    /// one without is under `native/data` here.
    pub directory: PathBuf,
    /// How long the start took, downloads included.
    pub elapsed_ms: u64,
    pub recommended_action: crate::Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StopOutcome {
    Stopped,
    /// `mash services start` has not set a service up on this computer.
    NotInstalled,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct StopResponse {
    pub outcome: StopOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directory: Option<PathBuf>,
}

/// The connection to a service `mash services start` set up here, for `mash init` to
/// offer: its address from the saved settings and the starter machine.
pub fn local_connection(host: &Host) -> Option<crate::config::SharedConfig> {
    let settings = std::fs::read_to_string(host.directory.join(SETTINGS)).ok()?;
    Some(crate::config::SharedConfig {
        group_id: GROUP.to_owned(),
        node_id: NODE.to_owned(),
        api_url: url(&settings),
        token_env: TOKEN.to_owned(),
        publication_redaction: crate::redaction::Policy::default(),
    })
}

/// The connection a service started here with its default settings has.
pub fn default_connection() -> crate::config::SharedConfig {
    crate::config::SharedConfig {
        group_id: GROUP.to_owned(),
        node_id: NODE.to_owned(),
        api_url: url(""),
        token_env: TOKEN.to_owned(),
        publication_redaction: crate::redaction::Policy::default(),
    }
}

fn url(settings: &str) -> String {
    let address = setting(settings, "MASH_BIND_ADDRESS").unwrap_or("127.0.0.1");
    // A service bound to every address is reached on this computer by loopback.
    let address = if address == "0.0.0.0" {
        "127.0.0.1"
    } else {
        address
    };
    let port = setting(settings, "MASH_PORT").map_or(PORT.to_string(), str::to_owned);
    format!("http://{address}:{port}")
}

/// Set the service up if it is not, bring it to this release, and start it,
/// with the runtime it was set up with or, for a new one, this system's.
pub async fn start(host: &Host) -> Result<StartResponse, AppError> {
    start_with(host, Choice::Auto).await
}

/// [`start`] with the runtime `--runtime` names.
pub async fn start_with(host: &Host, choice: Choice) -> Result<StartResponse, AppError> {
    begin(host, choice, "mash services start").await
}

/// [`start`] for a command that starts the service on the way: `again` is
/// what to run once the cause of a failure is put right.
pub async fn start_from(host: &Host, again: &str) -> Result<StartResponse, AppError> {
    begin(host, Choice::Auto, again).await
}

/// The settings file as it is; empty for a service that is not set up.
fn saved_settings(host: &Host) -> String {
    std::fs::read_to_string(host.directory.join(SETTINGS)).unwrap_or_default()
}

async fn begin(host: &Host, choice: Choice, again: &str) -> Result<StartResponse, AppError> {
    let began = std::time::Instant::now();
    let selected = selection::select(
        host.platform,
        choice,
        host.preferred.as_deref(),
        &saved_settings(host),
    )?;
    let (outcome, runtime, settings) = match selected {
        #[cfg(unix)]
        Selected::Native => {
            let (outcome, settings) = native::start(host, again, began).await?;
            (outcome, Runtime::Native, settings)
        }
        #[cfg(not(unix))]
        Selected::Native => {
            return Err(AppError::internal(
                "no service without containers on this system",
            ));
        }
        #[cfg(windows)]
        Selected::Wsl => {
            let (outcome, settings) = wsl::start(host).await?;
            (outcome, Runtime::Wsl, settings)
        }
        #[cfg(not(windows))]
        Selected::Wsl => return Err(AppError::internal("WSL 2 requires Windows")),
        Selected::Containers { only, save } => {
            containers::start(host, only, save, again, began).await?
        }
    };
    let token = setting(&settings, TOKEN)
        .ok_or_else(|| AppError::internal("the service settings hold no machine token"))?
        .to_owned();
    let tokens = host.tokens.clone();
    crate::blocking(move || crate::config::save_token(&tokens, TOKEN, &token)).await?;
    Ok(StartResponse {
        outcome,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        runtime,
        url: url(&settings),
        group_id: GROUP.to_owned(),
        node_id: NODE.to_owned(),
        token_env: TOKEN.to_owned(),
        directory: host.directory.clone(),
        elapsed_ms: mash_model::progress::milliseconds(began),
        recommended_action: crate::Action::Init,
    })
}

/// Whether `mash services start` has set a service up on this computer.
pub fn installed(host: &Host) -> bool {
    host.directory.join(SETTINGS).exists()
}

/// Whether the service here runs without containers.
#[cfg(unix)]
fn native(host: &Host) -> bool {
    selection::saved(&saved_settings(host)) == Some(Runtime::Native)
}

/// Where the history of the service set up here is, and what deletes it:
/// `mash uninstall` says so, because it never deletes it.
pub fn history_kept(host: &Host) -> String {
    if selection::saved(&saved_settings(host)) == Some(Runtime::Wsl) {
        return "The Mash service's history and credentials are in the Linux distribution selected for Mash. Unregistering that distribution deletes its data.".to_owned();
    }
    #[cfg(unix)]
    if native(host) {
        return format!(
            "The Mash service's history: its PostgreSQL and Qdrant data are in {}, and its credentials are in {}. Deleting that directory deletes the history for good.",
            native::Layout::new(&host.directory).data().display(),
            host.directory.display()
        );
    }
    let _ = host;
    "The Mash service's history: its PostgreSQL and Qdrant data are volumes of your container runtime, and its credentials are in ~/.mash/service. `docker compose down --volumes` run in that directory deletes the history for good.".to_owned()
}

/// What `mash doctor` can add about a service set up here that does not
/// answer.
pub fn diagnosis(host: &Host) -> Option<String> {
    #[cfg(unix)]
    if native(host) {
        return native::diagnosis(host);
    }
    let _ = host;
    None
}

/// A note for `mash doctor` about a service without containers that stops
/// when its user signs out, with the command that changes that.
pub async fn lingering(host: &Host) -> Option<(String, &'static str)> {
    #[cfg(unix)]
    if native(host) {
        return native::lingering(host).await;
    }
    let _ = host;
    None
}

/// Remove the service's containers and network for `mash uninstall`. Its
/// volumes, which hold the history, and its settings stay. For a service
/// without containers: stop it and remove its registration and downloaded
/// programs; its data directory and settings stay.
pub async fn remove(host: &Host) -> Result<(), AppError> {
    #[cfg(windows)]
    if selection::saved(&saved_settings(host)) == Some(Runtime::Wsl) {
        return wsl::stop(host).await;
    }
    #[cfg(unix)]
    if native(host) {
        return native::remove(host).await;
    }
    containers::remove(host, selection::saved(&saved_settings(host))).await
}

/// Stop the service's containers. Its data and settings stay.
pub async fn stop(host: &Host) -> Result<StopResponse, AppError> {
    if !installed(host) {
        return Ok(StopResponse {
            outcome: StopOutcome::NotInstalled,
            directory: None,
        });
    }
    #[cfg(unix)]
    if native(host) {
        native::stop(host).await?;
        return Ok(StopResponse {
            outcome: StopOutcome::Stopped,
            directory: Some(host.directory.clone()),
        });
    }
    let runtime = selection::saved(&saved_settings(host));
    #[cfg(windows)]
    if runtime == Some(Runtime::Wsl) {
        wsl::stop(host).await?;
        return Ok(StopResponse {
            outcome: StopOutcome::Stopped,
            directory: Some(host.directory.clone()),
        });
    }
    containers::stop(host, runtime).await?;
    Ok(StopResponse {
        outcome: StopOutcome::Stopped,
        directory: Some(host.directory.clone()),
    })
}
