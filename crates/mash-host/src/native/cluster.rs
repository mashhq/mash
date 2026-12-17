//! The pinned `PostgreSQL` tools run outside the owner, against one data
//! directory at a time: to create the history database, and to upgrade it
//! to a new major version. What they print goes to a log; credentials reach
//! them through private files and the environment, never command lines.
use super::database::{POSTGRES_VARIABLES, append, server_arguments, without_variables};
use crate::AppError;
use crate::platform::daemon::{self, Signal};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// The bound on one ordinary tool run, such as `initdb` or `psql`.
pub(super) const TOOL: Duration = Duration::from_mins(5);
const READY: Duration = Duration::from_mins(1);
pub(super) const STOP: Duration = Duration::from_mins(1);
/// No captured output of a query is longer.
const OUTPUT: u64 = 1024 * 1024;

/// What a failure says the history database was not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Purpose {
    Prepare,
    Upgrade,
    Deployment,
}

/// One unpacked `PostgreSQL` build and the log its tools write to.
pub(super) struct Tools<'a> {
    /// The build's directory: its `bin` holds the tools.
    pub(super) program: &'a Path,
    pub(super) log: &'a Path,
    pub(super) purpose: Purpose,
}

/// A `PostgreSQL` server started by [`Tools::serve`], on loopback only.
pub(super) struct Server<'a> {
    tools: &'a Tools<'a>,
    process: tokio::process::Child,
}

impl Tools<'_> {
    pub(super) fn tool(&self, name: &str) -> PathBuf {
        self.program.join("bin").join(name)
    }

    pub(super) fn failed(&self, what: &str) -> AppError {
        let log = self.log.display();
        let mut error = AppError::shared(match self.purpose {
            Purpose::Prepare => format!(
                "The history database was not prepared: {what}. What PostgreSQL said is in {log}. Nothing else was changed; run the command again once the cause is put right."
            ),
            Purpose::Upgrade => format!(
                "The history database was not upgraded: {what}. What PostgreSQL said is in {log}. Nothing was deleted. Run `mash services start` again once the cause is put right: it carries on from where this stopped, or puts the earlier database back if the upgraded one never started."
            ),
            Purpose::Deployment => format!(
                "The deployment database operation failed: {what}. PostgreSQL's private output is in {log}. The deployment must stop; do not retry an uncertain mutation automatically."
            ),
        });
        if self.purpose == Purpose::Deployment {
            error.error.retryable = false;
        }
        error
    }

    pub(super) fn command(&self, name: &str) -> tokio::process::Command {
        let mut command = tokio::process::Command::new(self.tool(name));
        without_variables(&mut command, POSTGRES_VARIABLES);
        command.stdin(Stdio::null()).kill_on_drop(true);
        command
    }

    /// Run one tool to its end within `bound`, its output kept in the log.
    pub(super) async fn run(
        &self,
        name: &str,
        arguments: &[OsString],
        environment: &[(&str, &str)],
        bound: Duration,
    ) -> Result<(), AppError> {
        self.run_in(name, arguments, environment, bound, None).await
    }

    /// [`Self::run`] in the working directory `directory`.
    pub(super) async fn run_in(
        &self,
        name: &str,
        arguments: &[OsString],
        environment: &[(&str, &str)],
        bound: Duration,
        directory: Option<&Path>,
    ) -> Result<(), AppError> {
        let mut command = self.command(name);
        if let Some(directory) = directory {
            command.current_dir(directory);
        }
        let log = append(self.log)?;
        let status = command
            .args(arguments)
            .envs(environment.iter().copied())
            .stdout(log.try_clone().map_err(AppError::io)?)
            .stderr(log)
            .status();
        match tokio::time::timeout(bound, status).await {
            Ok(Ok(status)) if status.success() => Ok(()),
            Ok(Ok(_)) => Err(self.failed(&format!("`{name}` failed"))),
            Ok(Err(error)) => Err(self.failed(&format!("`{name}` could not be run ({error})"))),
            Err(_) => Err(self.failed(&format!("`{name}` did not finish"))),
        }
    }

    /// Run one tool and return what it printed, bounded; what it says on
    /// its error output goes to the log.
    pub(super) async fn output(
        &self,
        name: &str,
        arguments: &[OsString],
        environment: &[(&str, &str)],
        bound: Duration,
    ) -> Result<String, AppError> {
        use tokio::io::AsyncReadExt as _;
        let mut child = self
            .command(name)
            .args(arguments)
            .envs(environment.iter().copied())
            .stdout(Stdio::piped())
            .stderr(append(self.log)?)
            .spawn()
            .map_err(|error| self.failed(&format!("`{name}` could not be run ({error})")))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| AppError::internal("tool output unavailable"))?;
        let ran = async {
            let mut text = String::new();
            stdout
                .take(OUTPUT)
                .read_to_string(&mut text)
                .await
                .map_err(|error| self.failed(&format!("`{name}` printed no text ({error})")))?;
            let status = child.wait().await.map_err(AppError::io)?;
            if status.success() {
                Ok(text)
            } else {
                Err(self.failed(&format!("`{name}` failed")))
            }
        };
        tokio::time::timeout(bound, ran)
            .await
            .map_err(|_| self.failed(&format!("`{name}` did not finish")))?
    }

    /// Start the server of this build on `data`, on `127.0.0.1:port`, and
    /// wait until it accepts connections.
    pub(super) async fn serve(&self, data: &Path, port: u16) -> Result<Server<'_>, AppError> {
        let log = append(self.log)?;
        let process = self
            .command("postgres")
            .args(server_arguments(data, port))
            .stdout(log.try_clone().map_err(AppError::io)?)
            .stderr(log)
            .spawn()
            .map_err(|error| self.failed(&format!("`postgres` could not be run ({error})")))?;
        let mut server = Server {
            tools: self,
            process,
        };
        let began = std::time::Instant::now();
        let ready: Vec<OsString> = [
            "--host=127.0.0.1".to_owned(),
            format!("--port={port}"),
            "--timeout=2".to_owned(),
        ]
        .map(OsString::from)
        .to_vec();
        while self.run("pg_isready", &ready, &[], TOOL).await.is_err() {
            if began.elapsed() > READY || matches!(server.process.try_wait(), Ok(Some(_)) | Err(_))
            {
                let _ = server.stop().await;
                return Err(self.failed(&format!("PostgreSQL did not start on 127.0.0.1:{port}")));
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Ok(server)
    }
}

/// `psql` connected as the superuser to `database` on the server at
/// `port`, with `extra` arguments after the connection's.
pub(super) fn psql_arguments(port: u16, database: &str, extra: &[&str]) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = [
        "--host=127.0.0.1".to_owned(),
        format!("--port={port}"),
        "--no-psqlrc".to_owned(),
        "--quiet".to_owned(),
        "--set=ON_ERROR_STOP=1".to_owned(),
        "--username=mash".to_owned(),
        format!("--dbname={database}"),
    ]
    .map(OsString::from)
    .to_vec();
    arguments.extend(extra.iter().map(OsString::from));
    arguments
}

impl Server<'_> {
    /// A fast shutdown, which leaves everything written on disk; an error
    /// when the server did not stop cleanly in time.
    pub(super) async fn stop(mut self) -> Result<(), AppError> {
        if let Some(process) = self.process.id() {
            let _ = daemon::signal(process, Signal::Interrupt);
        }
        match tokio::time::timeout(STOP, self.process.wait()).await {
            Ok(Ok(status)) if status.success() => Ok(()),
            _ => Err(self.tools.failed("PostgreSQL did not shut down cleanly")),
        }
    }
}
