//! The history database of a service without containers: a `PostgreSQL` data
//! directory created once with the pinned build, holding what the Compose
//! stack's `postgres-init.sh` creates. It is prepared beside its final place
//! and moved there whole, so a start that was interrupted begins again.
use super::layout::Layout;
use super::release::{POSTGRES_MAJOR, POSTGRES_VERSION};
use crate::AppError;
use crate::platform::daemon::{self, Signal};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// Which `PostgreSQL` build created the data directory, kept inside it.
pub(super) const BUILD_FILE: &str = "MASH_POSTGRES_BUILD";
/// What the pinned build's tools say while the database is prepared.
const LOG: &str = "prepare";
const TOOL: Duration = Duration::from_mins(5);
const READY: Duration = Duration::from_mins(1);
const STOP: Duration = Duration::from_mins(1);

/// The database and the analytics reader, as `postgres-init.sh` makes them
/// in the Compose stack. The reader's password comes from the environment.
const SCHEMA: &str = "CREATE DATABASE mash;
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

fn without_postgres_variables(command: &mut tokio::process::Command) {
    without_variables(command, POSTGRES_VARIABLES);
}

/// Whether a prepared data directory is there. One that another major
/// version of `PostgreSQL` created is refused: it cannot be read in place.
pub(super) fn existing(layout: &Layout) -> Result<bool, AppError> {
    let directory = layout.postgres();
    let Ok(major) = std::fs::read_to_string(directory.join("PG_VERSION")) else {
        return Ok(false);
    };
    let build =
        std::fs::read_to_string(directory.join(BUILD_FILE)).unwrap_or_else(|_| major.clone());
    let found = build.trim().split('.').next().unwrap_or_default();
    if found != POSTGRES_MAJOR {
        return Err(AppError::configuration(format!(
            "The history database in {} was created by PostgreSQL {}, and this Mash runs PostgreSQL {POSTGRES_MAJOR}, which cannot read it in place. Nothing was changed. With the Mash release that created it, run `mash export DIRECTORY`; then move that directory aside, run `mash services start` with this release and `mash import DIRECTORY`.",
            directory.display(),
            build.trim(),
        )));
    }
    Ok(true)
}

impl Database<'_> {
    fn tool(&self, name: &str) -> PathBuf {
        self.program.join("bin").join(name)
    }

    fn failed(&self, what: &str) -> AppError {
        AppError::shared(format!(
            "The history database was not prepared: {what}. What PostgreSQL said is in {}. Nothing else was changed; run the command again once the cause is put right.",
            self.layout.log(LOG).display()
        ))
    }

    /// Run one of the pinned tools to its end, its output kept in the log.
    async fn run(
        &self,
        name: &str,
        arguments: &[OsString],
        environment: &[(&str, &str)],
    ) -> Result<(), AppError> {
        let mut command = tokio::process::Command::new(self.tool(name));
        without_postgres_variables(&mut command);
        let log = append(&self.layout.log(LOG))?;
        let status = command
            .args(arguments)
            .envs(environment.iter().copied())
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(AppError::io)?)
            .stderr(log)
            .kill_on_drop(true)
            .status();
        match tokio::time::timeout(TOOL, status).await {
            Ok(Ok(status)) if status.success() => Ok(()),
            Ok(Ok(_)) => Err(self.failed(&format!("`{name}` failed"))),
            Ok(Err(error)) => Err(self.failed(&format!("`{name}` could not be run ({error})"))),
            Err(_) => Err(self.failed(&format!("`{name}` did not finish"))),
        }
    }

    /// Create the data directory when there is none. Returns whether it did.
    pub(super) async fn prepare(&self) -> Result<bool, AppError> {
        if existing(self.layout)? {
            return Ok(false);
        }
        let staging = self.layout.data().join("postgres.new");
        if staging.exists() {
            std::fs::remove_dir_all(&staging).map_err(AppError::io)?;
        }
        // `initdb` reads the superuser's password from a file, never from
        // its command line.
        let password = self.layout.root.join("initdb.password");
        crate::platform::write_private(&password, self.password, 0o600).map_err(AppError::io)?;
        let mut arguments: Vec<OsString> = vec!["--pgdata".into(), staging.clone().into()];
        arguments.extend(
            [
                "--username=mash",
                "--auth=scram-sha-256",
                "--encoding=UTF8",
                // Text is ordered by code point, by PostgreSQL itself: the
                // order does not depend on this system's C library or ICU,
                // so it cannot change under an index when either is upgraded.
                "--locale-provider=builtin",
                "--builtin-locale=C.UTF-8",
                "--locale=C",
            ]
            .map(OsString::from),
        );
        let mut file: OsString = "--pwfile=".into();
        file.push(&password);
        arguments.push(file);
        let created = self.run("initdb", &arguments, &[]).await;
        let _ = std::fs::remove_file(&password);
        created?;
        self.create_schema(&staging).await?;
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

    /// Run the new database long enough to create what the server expects.
    async fn create_schema(&self, data: &Path) -> Result<(), AppError> {
        let port = self.port.to_string();
        let mut command = tokio::process::Command::new(self.tool("postgres"));
        without_postgres_variables(&mut command);
        let log = append(&self.layout.log(LOG))?;
        let mut server = command
            .args(server_arguments(data, self.port))
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(AppError::io)?)
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| self.failed(&format!("`postgres` could not be run ({error})")))?;
        let made = async {
            let address = ["--host=127.0.0.1".into(), format!("--port={port}").into()];
            let began = std::time::Instant::now();
            let mut ready = address.to_vec();
            ready.push("--timeout=2".into());
            while self.run("pg_isready", &ready, &[]).await.is_err() {
                if began.elapsed() > READY || matches!(server.try_wait(), Ok(Some(_)) | Err(_)) {
                    return Err(
                        self.failed(&format!("PostgreSQL did not start on 127.0.0.1:{port}"))
                    );
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let script = self.layout.root.join("schema.sql");
            crate::platform::write_private(&script, SCHEMA, 0o600).map_err(AppError::io)?;
            let mut arguments = address.to_vec();
            arguments.extend(
                [
                    "--no-psqlrc",
                    "--quiet",
                    "--set=ON_ERROR_STOP=1",
                    "--username=mash",
                    "--dbname=postgres",
                ]
                .map(OsString::from),
            );
            let mut file: OsString = "--file=".into();
            file.push(&script);
            arguments.push(file);
            let environment = [
                ("PGPASSWORD", self.password),
                ("MASH_ANALYTICS_POSTGRES_PASSWORD", self.reader_password),
            ];
            let ran = self.run("psql", &arguments, &environment).await;
            let _ = std::fs::remove_file(&script);
            ran
        }
        .await;
        // A fast shutdown, so everything created is on disk before the move.
        if let Some(process) = server.id() {
            let _ = daemon::signal(process, Signal::Interrupt);
        }
        let stopped = tokio::time::timeout(STOP, server.wait()).await;
        made?;
        match stopped {
            Ok(Ok(status)) if status.success() => Ok(()),
            _ => Err(self.failed("PostgreSQL did not shut down cleanly")),
        }
    }
}

/// How the pinned `PostgreSQL` is started: on loopback only, with no Unix
/// socket, on the service's own port.
pub(super) fn server_arguments(data: &Path, port: u16) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = vec!["-D".into(), data.into()];
    for setting in [
        format!("port={port}"),
        "listen_addresses=127.0.0.1".to_owned(),
        "unix_socket_directories=".to_owned(),
        "shared_buffers=256MB".to_owned(),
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
