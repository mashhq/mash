//! `mash services start` and `mash services stop`: the Mash service on this computer. `start`
//! writes the service's Compose files into Mash's own directory, generates
//! its credentials once, and has Docker or Podman run the stack: the Mash
//! server, `PostgreSQL` with `TimescaleDB`, Qdrant and the Insights runtime. The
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

mod progress;
mod runtime;
#[cfg(test)]
pub(in crate::core) mod tests;
pub(crate) use runtime::Runtime;
use runtime::{Found, runtime};

/// The stack's files, as `deployment/compose` has them.
const FILES: &[(&str, &str)] = &[
    (
        "compose.yaml",
        include_str!("../../deployment/compose/compose.yaml"),
    ),
    (
        "server.toml",
        include_str!("../../deployment/compose/server.toml"),
    ),
    (
        "postgres-init.sh",
        include_str!("../../deployment/compose/postgres-init.sh"),
    ),
    (
        "timescaledb-init.sql",
        include_str!("../../deployment/compose/timescaledb-init.sql"),
    ),
];
const SETTINGS: &str = ".env";
const VERSION_FILE: &str = "VERSION";
/// What Compose said during the last start.
const LOG_FILE: &str = "start.log";
const REGISTRY: &str = "ghcr.io/mashhq";
/// The machine the starter `server.toml` authorizes, and where its token goes.
const GROUP: &str = "personal";
const NODE: &str = "desktop";
pub(crate) const TOKEN: &str = "MASH_NODE_TOKEN";
const SECRETS: [&str; 4] = [
    "MASH_POSTGRES_PASSWORD",
    "MASH_ANALYTICS_POSTGRES_PASSWORD",
    "MASH_QDRANT_KEY",
    TOKEN,
];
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

fn setting<'a>(settings: &'a str, name: &str) -> Option<&'a str> {
    settings
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .filter(|value| !value.is_empty())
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

fn secret() -> Result<String, AppError> {
    use std::fmt::Write as _;
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| AppError::internal("create service credential"))?;
    Ok(bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

/// The settings file for this release: its images, and every credential and
/// address already there kept as it is, because the database and the
/// machines already hold those values.
fn settings(previous: &str, version: &str, first_port: fn() -> u16) -> Result<String, AppError> {
    use std::fmt::Write as _;
    let registry = std::env::var("MASH_IMAGE_REGISTRY").unwrap_or_else(|_| REGISTRY.to_owned());
    let image = |name: &str, variable: &str| {
        std::env::var(variable).unwrap_or_else(|_| format!("{registry}/{name}:{version}"))
    };
    let mut text = format!(
        "# Written by `mash services start` for Mash {version}. Keep this file private.\nMASH_SERVER_IMAGE={}\nMASH_INSIGHTS_IMAGE={}\nMASH_POSTGRES_IMAGE={}\n",
        image("mash-server", "MASH_SERVER_IMAGE"),
        image("mash-insights", "MASH_INSIGHTS_IMAGE"),
        image("mash-postgres", "MASH_POSTGRES_IMAGE"),
    );
    for name in SECRETS {
        let value = match setting(previous, name) {
            Some(value) => value.to_owned(),
            None => secret()?,
        };
        let _ = writeln!(text, "{name}={value}");
    }
    let address = setting(previous, "MASH_BIND_ADDRESS").unwrap_or("127.0.0.1");
    let port = match setting(previous, "MASH_PORT") {
        Some(port) => port.to_owned(),
        None => first_port().to_string(),
    };
    let _ = writeln!(text, "MASH_BIND_ADDRESS={address}\nMASH_PORT={port}");
    // Limits the reader raised, for a history too large for the defaults.
    for name in ["MASH_POSTGRES_MEMORY", "MASH_SERVER_MEMORY"] {
        if let Some(value) = setting(previous, name) {
            let _ = writeln!(text, "{name}={value}");
        }
    }
    Ok(text)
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
    let Found {
        runtime,
        program,
        events,
    } = runtime(host, again).await?;
    display.did(
        1,
        &format!("{} with Compose answers", runtime.name()),
        began.elapsed(),
    );
    let (outcome, settings) = prepare(host, version).await?;
    let up = [
        "up",
        "--detach",
        "--wait",
        "--wait-timeout",
        "900",
        "--remove-orphans",
    ];
    let said = if events {
        let mut arguments = compose(&host.directory, &up);
        arguments.splice(1..1, ["--progress".into(), "json".into()]);
        let started =
            crate::platform::process::watch(&program, &arguments, &host.directory, START, |line| {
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
            crate::platform::process::run(&program, &arguments, &host.directory, true, START)
                .await?;
        (!started.success).then(|| format!("{} said why above.", runtime.name()))
    };
    if let Some(said) = said {
        return Err(AppError::shared(format!(
            "The Mash service did not start. {} If another program uses its port, set MASH_PORT in {settings} and run `{again}` again. Nothing was deleted.",
            said.trim_start(),
            settings = host.directory.join(SETTINGS).display(),
        )));
    }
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

/// Write the service's files for this release, keeping what it already has,
/// and say what kind of start this is.
async fn prepare(host: &Host, version: &'static str) -> Result<(StartOutcome, String), AppError> {
    let directory = host.directory.clone();
    let first_port = host.first_port;
    crate::blocking(move || {
        let previous = std::fs::read_to_string(directory.join(SETTINGS)).unwrap_or_default();
        let earlier = std::fs::read_to_string(directory.join(VERSION_FILE)).unwrap_or_default();
        // Settings without a machine token were prepared by hand before a
        // first start, to choose a port for example: still a first start.
        let outcome = if setting(&previous, TOKEN).is_none() {
            StartOutcome::Installed
        } else if earlier.trim() == version {
            StartOutcome::Started
        } else {
            StartOutcome::Upgraded
        };
        let settings = settings(&previous, version, first_port)?;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        crate::platform::private_directory(&mut builder);
        builder.create(&directory).map_err(AppError::io)?;
        for (name, text) in FILES {
            crate::platform::write_private(&directory.join(name), text, 0o644)
                .map_err(AppError::io)?;
        }
        crate::platform::write_private(&directory.join(SETTINGS), &settings, 0o600)
            .map_err(AppError::io)?;
        crate::platform::write_private(
            &directory.join(VERSION_FILE),
            &format!("{version}\n"),
            0o644,
        )
        .map_err(AppError::io)?;
        Ok((outcome, settings))
    })
    .await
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
