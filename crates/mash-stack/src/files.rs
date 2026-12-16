//! The service's files and settings as `mash services start` writes them.
use super::runtime::Runtime;
use super::selection::RUNTIME;
use super::{Host, StartOutcome, TOKEN};
use crate::AppError;

/// The Compose stack's server configuration, before any `[annotation]`.
pub(super) const SERVER_TOML: &str = include_str!("../../../deployment/compose/server.toml");
/// The stack's files, as `deployment/compose` has them.
const FILES: &[(&str, &str)] = &[
    (
        "compose.yaml",
        include_str!("../../../deployment/compose/compose.yaml"),
    ),
    ("server.toml", SERVER_TOML),
    (
        "postgres-init.sh",
        include_str!("../../../deployment/compose/postgres-init.sh"),
    ),
];
/// A file earlier releases wrote and this one does not use.
const RETIRED: &[&str] = &["timescaledb-init.sql"];
pub(super) const SETTINGS: &str = ".env";
pub(super) const VERSION_FILE: &str = "VERSION";
const REGISTRY: &str = "ghcr.io/mashhq";
pub(super) const SECRETS: [&str; 4] = [
    "MASH_POSTGRES_PASSWORD",
    "MASH_ANALYTICS_POSTGRES_PASSWORD",
    "MASH_QDRANT_KEY",
    TOKEN,
];
/// What the settings of a release through 0.4 name and this one never writes:
/// the image of the `TimescaleDB` database those releases kept history in.
const EARLIER_DATABASE: [&str; 2] = ["mash-postgres", "timescaledb"];

pub(super) fn setting<'a>(settings: &'a str, name: &str) -> Option<&'a str> {
    settings
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .filter(|value| !value.is_empty())
}

/// Whether these settings are from a release through 0.4, whose history is
/// in a database this release does not read.
fn before_the_new_database(previous: &str) -> bool {
    setting(previous, "MASH_POSTGRES_IMAGE")
        .is_some_and(|image| EARLIER_DATABASE.iter().any(|name| image.contains(name)))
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

/// The ports the programs of a service without containers listen on, on
/// loopback: `PostgreSQL`, and Qdrant's HTTP and gRPC.
pub(super) const NATIVE_PORTS: [&str; 3] = [
    "MASH_POSTGRES_PORT",
    "MASH_QDRANT_PORT",
    "MASH_QDRANT_GRPC_PORT",
];
/// Where the Insights runtime of a service without containers listens once
/// `mash insights install` installed it, and the token only it and the
/// server hold: any local program can reach a loopback port.
pub(super) const INSIGHTS_PORT: &str = "MASH_INSIGHTS_PORT";
pub(super) const INSIGHTS_TOKEN: &str = "MASH_INSIGHTS_TOKEN";
/// Whether a service in containers runs the Insights runtime: `on` or `off`.
pub(super) const INSIGHTS: &str = "MASH_INSIGHTS";

/// Whether these settings of a service in containers turn the Insights
/// runtime on. Settings from before it could be turned off, which have a
/// machine token and no choice, had it running and keep it; a new service
/// starts without it.
pub(super) fn insights_on(settings: &str) -> bool {
    setting(settings, INSIGHTS)
        .map_or_else(|| setting(settings, TOKEN).is_some(), |value| value == "on")
}

/// Ports nothing on this computer listens on, each different.
fn free_ports<const N: usize>() -> Result<[u16; N], AppError> {
    let mut listeners = Vec::new();
    let mut ports = [0; N];
    for port in &mut ports {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .map_err(AppError::io)?;
        *port = listener.local_addr().map_err(AppError::io)?.port();
        listeners.push(listener);
    }
    Ok(ports)
}

/// The settings file for this release: its images, and every credential and
/// address already there kept as it is, because the database and the
/// machines already hold those values. `runtime` is the one to save; `None`
/// keeps a service from before runtimes were saved as it is.
fn settings(
    previous: &str,
    version: &str,
    first_port: fn() -> u16,
    runtime: Option<Runtime>,
) -> Result<String, AppError> {
    use std::fmt::Write as _;
    let native = runtime == Some(Runtime::Native);
    let mut text =
        format!("# Written by `mash services start` for Mash {version}. Keep this file private.\n");
    if let Some(runtime) = runtime {
        let _ = writeln!(text, "{RUNTIME}={}", runtime.setting());
    }
    if !native {
        let registry = std::env::var("MASH_IMAGE_REGISTRY").unwrap_or_else(|_| REGISTRY.to_owned());
        let image = |name: &str, variable: &str| {
            std::env::var(variable).unwrap_or_else(|_| format!("{registry}/{name}:{version}"))
        };
        let _ = writeln!(
            text,
            "MASH_SERVER_IMAGE={}\nMASH_INSIGHTS_IMAGE={}",
            image("mash-server", "MASH_SERVER_IMAGE"),
            image("mash-insights", "MASH_INSIGHTS_IMAGE"),
        );
        // The Compose file pins stock PostgreSQL; only an image named in the
        // environment, for a private registry or a test, replaces it.
        if let Ok(image) = std::env::var("MASH_POSTGRES_IMAGE") {
            let _ = writeln!(text, "MASH_POSTGRES_IMAGE={image}");
        }
        // The runtime's container is in a Compose profile of its own, which
        // `.env` turns on, and the server is told its address only then.
        if insights_on(previous) {
            let _ = writeln!(
                text,
                "{INSIGHTS}=on\nCOMPOSE_PROFILES={}\nMASH_INSIGHTS_URL=http://insights:8790",
                super::containers::INSIGHTS_PROFILE
            );
        } else {
            let _ = writeln!(text, "{INSIGHTS}=off");
        }
    }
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
    if native {
        // Chosen free once and kept: the programs' own files name them.
        let free = free_ports::<4>()?;
        for (name, free) in NATIVE_PORTS.into_iter().chain([INSIGHTS_PORT]).zip(free) {
            let port = setting(previous, name).map_or(free.to_string(), str::to_owned);
            let _ = writeln!(text, "{name}={port}");
        }
        let token = match setting(previous, INSIGHTS_TOKEN) {
            Some(token) => token.to_owned(),
            None => secret()?,
        };
        let _ = writeln!(text, "{INSIGHTS_TOKEN}={token}");
    }
    // Settings the reader added: limits raised for a history too large for
    // the defaults, and search by meaning for a service without containers.
    for name in [
        "MASH_POSTGRES_MEMORY",
        "MASH_SERVER_MEMORY",
        "MASH_EMBEDDINGS",
        "MASH_EMBEDDINGS_URL",
        "MASH_EMBEDDING_TOKEN",
        "MASH_MODELS_DIR",
    ] {
        if let Some(value) = setting(previous, name) {
            let _ = writeln!(text, "{name}={value}");
        }
    }
    Ok(text)
}

/// What a start found and wrote.
pub(super) struct Prepared {
    pub(super) outcome: StartOutcome,
    pub(super) settings: String,
    /// The service was last started by a release through 0.4. Its history
    /// stays in that release's volumes, and this start begins a new database.
    pub(super) new_database: bool,
}

/// Write the service's files for this release, keeping what it already has,
/// and say what kind of start this is. `runtime` is the one to save in the
/// settings; a service without containers gets no Compose files.
pub(super) async fn prepare(
    host: &Host,
    version: &'static str,
    runtime: Option<Runtime>,
) -> Result<Prepared, AppError> {
    let directory = host.directory.clone();
    let first_port = host.first_port;
    let annotating = host.annotation;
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
        let native = runtime == Some(Runtime::Native);
        let new_database = !native && before_the_new_database(&previous);
        let mut settings = settings(&previous, version, first_port, runtime)?;
        if !native && setting(&settings, "MASH_MODELS_DIR").is_none() {
            // The server reads Mash's own models directory, mounted
            // read-only; it is made empty when `mash models install` has
            // not filled it, as a bind mount needs it to exist.
            let models = directory
                .parent()
                .map_or_else(|| directory.join("models"), |home| home.join("models"));
            std::fs::create_dir_all(&models).map_err(AppError::io)?;
            let _ = std::fmt::Write::write_fmt(
                &mut settings,
                format_args!("MASH_MODELS_DIR={}\n", models.display()),
            );
        }
        // The server in containers uses the node's assistant when it has one
        // and annotates when the node opted in; its configuration and
        // settings say so, and change when that does.
        let (server, annotation) =
            super::annotation::compose_files(SERVER_TOML, annotating().as_ref());
        if !native {
            settings.push_str(&annotation);
        }
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        crate::platform::private_directory(&mut builder);
        builder.create(&directory).map_err(AppError::io)?;
        for (name, text) in FILES.iter().filter(|_| !native) {
            let text = if *name == "server.toml" {
                &server
            } else {
                *text
            };
            crate::platform::write_private(&directory.join(name), text, 0o644)
                .map_err(AppError::io)?;
        }
        for name in RETIRED {
            let _ = std::fs::remove_file(directory.join(name));
        }
        crate::platform::write_private(&directory.join(SETTINGS), &settings, 0o600)
            .map_err(AppError::io)?;
        crate::platform::write_private(
            &directory.join(VERSION_FILE),
            &format!("{version}\n"),
            0o644,
        )
        .map_err(AppError::io)?;
        Ok(Prepared {
            outcome,
            settings,
            new_database,
        })
    })
    .await
}
