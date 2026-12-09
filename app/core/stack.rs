//! `mash services start` and `mash services stop`: the Mash service on this computer. `start`
//! writes the service's Compose files into Mash's own directory, generates
//! its credentials once, and has Docker or Podman run the stack: the Mash
//! server, `PostgreSQL`, Qdrant and the Insights runtime. The
//! images are the ones published with this release, so upgrading `mash` and
//! running `start` again upgrades the service. `stop` stops the containers.
//! Neither ever deletes data: the history lives in the stack's named volumes.
//!
//! The files are the ones in `deployment/compose`, built into this program,
//! so the client and the service it starts always belong together.
use crate::AppError;
use serde::Serialize;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

mod files;
mod progress;
mod runtime;
#[cfg(test)]
pub(in crate::core) mod tests;
#[cfg(all(test, unix))]
use files::SECRETS;
#[cfg(all(test, unix))]
use files::VERSION_FILE;
use files::{Prepared, SETTINGS, prepare, setting};
pub(crate) use runtime::Runtime;
use runtime::{Found, runtime};

/// What Compose said during the last start.
const LOG_FILE: &str = "start.log";
/// The machine the starter `server.toml` authorizes, and where its token goes.
const GROUP: &str = "personal";
const NODE: &str = "desktop";
pub(crate) const TOKEN: &str = "MASH_NODE_TOKEN";
/// Said once, on the first start after a release through 0.4.
const NEW_DATABASE: &str = "This release keeps history in a new PostgreSQL database, which starts empty. The history the earlier release indexed is untouched in its own volumes (`mash_postgres` and `mash_qdrant`), which this release does not read. Run `mash index` to index your agents' histories again. To bring saved notes across, or to remove the old volumes, see https://getmash.io/upgrades/#upgrade-from-mash-04";
const START: Duration = Duration::from_mins(30);

/// Where the service's files live and where a container runtime is looked for.
pub struct Host {
    pub directory: PathBuf,
    /// The PATH value searched for `docker` and `podman`.
    pub path: OsString,
    /// Where this machine's saved tokens are kept.
    pub tokens: PathBuf,
    /// The port a service set up for the first time listens on.
    pub first_port: fn() -> u16,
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
        Ok(Self {
            directory: home.join("service"),
            path: std::env::var_os("PATH").unwrap_or_default(),
            tokens: home.join("node.env"),
            first_port: free_port,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StartOutcome {
    /// Credentials were generated and the service started for the first time.
    Installed,
    /// The service moved to this release's images; credentials and data kept.
    Upgraded,
    /// The service was already set up for this release and is running.
    Started,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct StartResponse {
    pub(crate) outcome: StartOutcome,
    /// The release whose images the service runs.
    pub(crate) version: String,
    pub(crate) runtime: Runtime,
    /// Where the service answers, and the machine it knows this computer as.
    pub(crate) url: String,
    pub(crate) group_id: String,
    pub(crate) node_id: String,
    /// The variable name this machine's token is saved under.
    pub(crate) token_env: String,
    /// The service's files and credentials. Its history is in the container
    /// runtime's volumes, not here.
    pub(crate) directory: PathBuf,
    /// How long the start took, downloads included.
    pub(crate) elapsed_ms: u64,
    pub(crate) recommended_action: crate::Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StopOutcome {
    Stopped,
    /// `mash services start` has not set a service up on this computer.
    NotInstalled,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct StopResponse {
    pub(crate) outcome: StopOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) directory: Option<PathBuf>,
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

fn compose(directory: &Path, rest: &[&str]) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = vec![
        "compose".into(),
        "--project-directory".into(),
        directory.into(),
        "--file".into(),
        directory.join("compose.yaml").into(),
    ];
    arguments.extend(rest.iter().map(Into::into));
    arguments
}

/// Set the service up if it is not, bring it to this release, and start it.
pub async fn start(host: &Host) -> Result<StartResponse, AppError> {
    start_from(host, "mash services start").await
}

/// [`start`] for a command that starts the service on the way: `again` is
/// what to run once the cause of a failure is put right.
pub(crate) async fn start_from(host: &Host, again: &str) -> Result<StartResponse, AppError> {
    use std::io::IsTerminal as _;
    let began = std::time::Instant::now();
    let version = env!("CARGO_PKG_VERSION");
    eprintln!(
        "Starting the Mash service {version} on this computer. The first start downloads its images, about 0.6 GB."
    );
    let mut display = progress::Display::new(std::io::stderr(), std::io::stderr().is_terminal());
    display.doing(1, "Checking for Docker or Podman");
    let found = runtime(host, again).await?;
    display.did(
        1,
        &format!("{} with Compose answers", found.runtime.name()),
        began.elapsed(),
    );
    let Prepared {
        outcome,
        settings,
        new_database,
    } = prepare(host, version).await?;
    up(host, &found, display, began, again).await?;
    if new_database {
        eprintln!("{NEW_DATABASE}");
    }
    let Found { runtime, .. } = found;
    let token = setting(&settings, TOKEN)
        .ok_or_else(|| AppError::internal("the service settings hold no machine token"))?
        .to_owned();
    let tokens = host.tokens.clone();
    crate::blocking(move || crate::config::save_token(&tokens, TOKEN, &token)).await?;
    Ok(StartResponse {
        outcome,
        version: version.to_owned(),
        runtime,
        url: url(&settings),
        group_id: GROUP.to_owned(),
        node_id: NODE.to_owned(),
        token_env: TOKEN.to_owned(),
        directory: host.directory.clone(),
        elapsed_ms: crate::progress::milliseconds(began),
        recommended_action: crate::Action::Init,
    })
}

/// Have Compose bring the stack up and wait until it is healthy.
async fn up(
    host: &Host,
    found: &Found,
    mut display: progress::Display<std::io::Stderr>,
    began: std::time::Instant,
    again: &str,
) -> Result<(), AppError> {
    let Found {
        runtime,
        program,
        events,
    } = found;
    let up = [
        "up",
        "--detach",
        "--wait",
        "--wait-timeout",
        "900",
        "--remove-orphans",
    ];
    let said = if *events {
        let mut arguments = compose(&host.directory, &up);
        arguments.splice(1..1, ["--progress".into(), "json".into()]);
        let started =
            crate::platform::process::watch(program, &arguments, &host.directory, START, |line| {
                display.event(line, began.elapsed());
            })
            .await?;
        let progress = display.finish(started.success, began.elapsed());
        let log = host.directory.join(LOG_FILE);
        let _ = crate::platform::write_private(&log, progress.log(), 0o600);
        (!started.success).then(|| {
            format!(
                "{} Compose's output is in {}.",
                progress
                    .failure()
                    .map_or_else(String::new, |failure| format!(
                        "{} said: {failure}.",
                        runtime.name()
                    )),
                log.display()
            )
        })
    } else {
        // A Compose without the events format shows its own output.
        let arguments = compose(&host.directory, &up);
        let started =
            crate::platform::process::run(program, &arguments, &host.directory, true, START)
                .await?;
        (!started.success).then(|| format!("{} said why above.", runtime.name()))
    };
    match said {
        None => Ok(()),
        Some(said) => Err(AppError::shared(format!(
            "The Mash service did not start. {} If another program uses its port, set MASH_PORT in {settings} and run `{again}` again. Nothing was deleted.",
            said.trim_start(),
            settings = host.directory.join(SETTINGS).display(),
        ))),
    }
}

/// Whether `mash services start` has set a service up on this computer.
pub fn installed(host: &Host) -> bool {
    host.directory.join(SETTINGS).exists()
}

/// Remove the service's containers and network for `mash uninstall`. Its
/// volumes, which hold the history, and its settings stay.
pub async fn remove(host: &Host) -> Result<(), AppError> {
    let Found {
        runtime, program, ..
    } = runtime(host, "mash uninstall").await?;
    let removed = crate::platform::process::run(
        &program,
        &compose(&host.directory, &["down", "--remove-orphans"]),
        &host.directory,
        true,
        Duration::from_mins(5),
    )
    .await?;
    if removed.success {
        Ok(())
    } else {
        Err(AppError::shared(format!(
            "The Mash service's containers were not removed; {} said why above.",
            runtime.name()
        )))
    }
}

/// Stop the service's containers. Its data and settings stay.
pub async fn stop(host: &Host) -> Result<StopResponse, AppError> {
    if !installed(host) {
        return Ok(StopResponse {
            outcome: StopOutcome::NotInstalled,
            directory: None,
        });
    }
    let Found {
        runtime, program, ..
    } = runtime(host, "mash services stop").await?;
    let stopped = crate::platform::process::run(
        &program,
        &compose(&host.directory, &["stop"]),
        &host.directory,
        true,
        Duration::from_mins(5),
    )
    .await?;
    if !stopped.success {
        return Err(AppError::shared(format!(
            "The Mash service did not stop; {} said why above.",
            runtime.name()
        )));
    }
    Ok(StopResponse {
        outcome: StopOutcome::Stopped,
        directory: Some(host.directory.clone()),
    })
}
