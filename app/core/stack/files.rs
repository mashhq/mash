//! The service's files and settings as `mash services start` writes them.
use super::{Host, StartOutcome, TOKEN};
use crate::AppError;

/// The stack's files, as `deployment/compose` has them.
const FILES: &[(&str, &str)] = &[
    (
        "compose.yaml",
        include_str!("../../../deployment/compose/compose.yaml"),
    ),
    (
        "server.toml",
        include_str!("../../../deployment/compose/server.toml"),
    ),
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
        "# Written by `mash services start` for Mash {version}. Keep this file private.\nMASH_SERVER_IMAGE={}\nMASH_INSIGHTS_IMAGE={}\n",
        image("mash-server", "MASH_SERVER_IMAGE"),
        image("mash-insights", "MASH_INSIGHTS_IMAGE"),
    );
    // The Compose file pins stock PostgreSQL; only an image named in the
    // environment, for a private registry or a test, replaces it.
    if let Ok(image) = std::env::var("MASH_POSTGRES_IMAGE") {
        let _ = writeln!(text, "MASH_POSTGRES_IMAGE={image}");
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
    // Limits the reader raised, for a history too large for the defaults.
    for name in ["MASH_POSTGRES_MEMORY", "MASH_SERVER_MEMORY"] {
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
/// and say what kind of start this is.
pub(super) async fn prepare(host: &Host, version: &'static str) -> Result<Prepared, AppError> {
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
        let new_database = before_the_new_database(&previous);
        let settings = settings(&previous, version, first_port)?;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        crate::platform::private_directory(&mut builder);
        builder.create(&directory).map_err(AppError::io)?;
        for (name, text) in FILES {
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
