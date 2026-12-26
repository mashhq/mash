//! The history database of a service without containers: a `PostgreSQL` data
//! directory created once with the pinned build, holding what the Compose
//! stack's `postgres-init.sh` creates. It is prepared beside its final place
//! and moved there whole, so a start that was interrupted begins again.
use super::cluster::{Purpose, TOOL, Tools, psql_arguments};
use super::layout::Layout;
use super::release::{POSTGRES_MAJOR, POSTGRES_VERSION};
use crate::AppError;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Which `PostgreSQL` build created the data directory, kept inside it.
pub(super) const BUILD_FILE: &str = "MASH_POSTGRES_BUILD";
/// What the pinned build's tools say while the database is prepared.
const LOG: &str = "prepare";

/// How every data directory is created: owned by `mash`, with its password,
/// and text ordered by code point, by `PostgreSQL` itself, so the order
/// does not depend on this system's C library or ICU and cannot change
/// under an index when either is upgraded.
pub(super) const INITDB: [&str; 6] = [
    "--username=mash",
    "--auth=scram-sha-256",
    "--encoding=UTF8",
    "--locale-provider=builtin",
    "--builtin-locale=C.UTF-8",
    "--locale=C",
];

/// The database and the analytics reader, as `postgres-init.sh` makes them
/// in the Compose stack. The reader's password comes from the environment.
pub(super) const SCHEMA: &str = "CREATE DATABASE mash;
\\connect mash
\\getenv reader_password MASH_ANALYTICS_POSTGRES_PASSWORD
CREATE ROLE mash_analytics_reader LOGIN PASSWORD :'reader_password'
    NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;
GRANT mash_analytics_reader TO mash WITH INHERIT TRUE, SET FALSE;
";

/// What preparing the database needs.
pub(super) struct Database<'a> {
    pub(super) layout: &'a Layout,
    /// The unpacked pinned `PostgreSQL`.
    pub(super) program: PathBuf,
    pub(super) port: u16,
    pub(super) password: &'a str,
    pub(super) reader_password: &'a str,
}

/// Variables such as `PGDATA` and `PGPORT` in this user's environment are
/// for another `PostgreSQL`.
pub(super) const POSTGRES_VARIABLES: &[&str] = &["PG"];

/// Keep from a program the variables of this user's environment whose names
/// start with one of `prefixes`.
pub(super) fn without_variables(command: &mut tokio::process::Command, prefixes: &[&str]) {
    for (name, _) in std::env::vars_os() {
        let name_text = name.to_string_lossy();
        if prefixes.iter().any(|prefix| name_text.starts_with(prefix)) {
            command.env_remove(&name);
        }
    }
}

/// Written into a data directory that an upgrade kept beside the one it
/// upgraded: it shares that one's files and must never be started again.
pub(super) const KEPT_FILE: &str = "MASH_UPGRADED";

/// What is in a data directory, as against the major version this release
/// runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Found {
    Missing,
    Current,
    /// An earlier major's, which an upgrade moves to this one in place.
    Earlier {
        major: u32,
        build: String,
    },
    /// A newer major's, or one whose version cannot be read.
    Other {
        build: String,
    },
    /// An earlier major's directory that an upgrade with links left behind.
    Kept {
        build: String,
    },
}

/// The build that created a data directory: its own record, or the major
/// version `PostgreSQL` writes into every one.
pub(super) fn build(directory: &Path) -> Option<String> {
    let major = std::fs::read_to_string(directory.join("PG_VERSION")).ok()?;
    let build =
        std::fs::read_to_string(directory.join(BUILD_FILE)).unwrap_or_else(|_| major.clone());
    Some(build.trim().to_owned())
}

/// The major version of a build such as `19.0.0`.
pub(super) fn major(build: &str) -> Option<u32> {
    build.split('.').next()?.parse().ok()
}

pub(super) fn found(directory: &Path, current: u32) -> Found {
    let Some(build) = build(directory) else {
        return Found::Missing;
    };
    let global = directory.join("global");
    if directory.join(KEPT_FILE).exists()
        || (!global.join("pg_control").exists() && global.join("pg_control.old").exists())
    {
        return Found::Kept { build };
    }
    match major(&build) {
        Some(major) if major == current => Found::Current,
        Some(major) if major < current => Found::Earlier { major, build },
        _ => Found::Other { build },
    }
}

/// The refusal for a data directory this release cannot start.
pub(super) fn refusal(directory: &Path, found: &Found) -> AppError {
    let place = directory.display();
    match found {
        Found::Kept { build } => AppError::configuration(format!(
            "{place} holds the PostgreSQL {build} history database that an upgrade kept. It shares its files with the upgraded one, so it must never be started again, and Mash refuses to. Nothing was changed. Put the upgraded database back in its place, or restore the backup the upgrade made: https://ragabond.ai/upgrades/#restore-the-upgrades-backup"
        )),
        Found::Earlier { build, .. } | Found::Other { build } => AppError::configuration(format!(
            "The history database in {place} was created by PostgreSQL {build}, and this Mash runs PostgreSQL {POSTGRES_MAJOR}, which cannot read it in place. Nothing was changed. With the Mash release that created it, run `mash export DIRECTORY`; then move that directory aside, run `mash services start` with this release and `mash import DIRECTORY`."
        )),
        Found::Missing | Found::Current => AppError::internal("no refusal for this database"),
    }
}

/// Whether a prepared data directory is there. One that another major
/// version of `PostgreSQL` created is refused: an earlier one is upgraded
/// before this is asked.
pub(super) fn existing(layout: &Layout) -> Result<bool, AppError> {
    let directory = layout.postgres();
    match found(&directory, current_major()) {
        Found::Missing => Ok(false),
        Found::Current => Ok(true),
        other => Err(refusal(&directory, &other)),
    }
}

/// The major version this release runs.
pub(super) fn current_major() -> u32 {
    major(POSTGRES_MAJOR).unwrap_or_default()
}

/// Create an empty data directory at `data` with `tools`'s `initdb`, with
/// `password` for `mash` and `extra` arguments. The password reaches
/// `initdb` through a private file under `root`, never its command line.
pub(super) async fn initdb(
    tools: &Tools<'_>,
    root: &Path,
    data: &Path,
    password: &str,
    extra: &[&str],
) -> Result<(), AppError> {
    let file = root.join("initdb.password");
    crate::platform::write_private(&file, password, 0o600).map_err(AppError::io)?;
    let mut arguments: Vec<OsString> = vec!["--pgdata".into(), data.into()];
    arguments.extend(INITDB.iter().chain(extra).map(OsString::from));
    let mut option: OsString = "--pwfile=".into();
    option.push(&file);
    arguments.push(option);
    let created = tools.run("initdb", &arguments, &[], TOOL).await;
    let _ = std::fs::remove_file(&file);
    created
}

/// Run the psql `script` against the server at `port`, connected to the
/// `postgres` database, with `environment`. The script goes through a
/// private file under `root`.
pub(super) async fn script(
    tools: &Tools<'_>,
    root: &Path,
    port: u16,
    text: &str,
    environment: &[(&str, &str)],
) -> Result<(), AppError> {
    let file = root.join("schema.sql");
    crate::platform::write_private(&file, text, 0o600).map_err(AppError::io)?;
    let mut option: OsString = "--file=".into();
    option.push(&file);
    let mut arguments = psql_arguments(port, "postgres", &[]);
    arguments.push(option);
    let ran = tools.run("psql", &arguments, environment, TOOL).await;
    let _ = std::fs::remove_file(&file);
    ran
}

impl Database<'_> {
    /// Create the data directory when there is none. Returns whether it did.
    pub(super) async fn prepare(&self) -> Result<bool, AppError> {
        if existing(self.layout)? {
            return Ok(false);
        }
        let staging = self.layout.data().join("postgres.new");
        if staging.exists() {
            std::fs::remove_dir_all(&staging).map_err(AppError::io)?;
        }
        let log = self.layout.log(LOG);
        let tools = Tools {
            program: &self.program,
            log: &log,
            purpose: Purpose::Prepare,
        };
        initdb(&tools, &self.layout.root, &staging, self.password, &[]).await?;
        let server = tools.serve(&staging, self.port).await?;
        let environment = [
            ("PGPASSWORD", self.password),
            ("MASH_ANALYTICS_POSTGRES_PASSWORD", self.reader_password),
        ];
        let made = script(&tools, &self.layout.root, self.port, SCHEMA, &environment).await;
        // A fast shutdown, so everything created is on disk before the move.
        let stopped = server.stop().await;
        made?;
        stopped?;
        let (build, target) = (staging.join(BUILD_FILE), self.layout.postgres());
        crate::blocking(move || {
            crate::platform::write_private(&build, &format!("{POSTGRES_VERSION}\n"), 0o600)
                .map_err(AppError::io)?;
            std::fs::rename(&staging, &target).map_err(AppError::io)?;
            target
                .parent()
                .map_or(Ok(()), crate::platform::sync_directory)
                .map_err(AppError::io)
        })
        .await?;
        Ok(true)
    }
}

/// How the pinned `PostgreSQL` is started: on loopback only, with no Unix
/// socket, on the service's own port, keeping statement statistics.
pub(super) fn server_arguments(data: &Path, port: u16) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = vec!["-D".into(), data.into()];
    for setting in [
        format!("port={port}"),
        "listen_addresses=127.0.0.1".to_owned(),
        "unix_socket_directories=".to_owned(),
        "shared_buffers=256MB".to_owned(),
        // As the container's PostgreSQL: statement statistics for diagnosis,
        // top-level statements only and without utility commands; and the
        // shared buffers' contents restored after a start (autoprewarm).
        "shared_preload_libraries=pg_stat_statements,pg_prewarm".to_owned(),
        "pg_stat_statements.track=top".to_owned(),
        "pg_stat_statements.track_utility=off".to_owned(),
    ] {
        arguments.push("-c".into());
        arguments.push(setting.into());
    }
    arguments
}

/// A log file opened to add to, private to this user.
pub(super) fn append(path: &Path) -> Result<std::fs::File, AppError> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    crate::platform::private_file(&mut options);
    options.open(path).map_err(AppError::io)
}
