//! Which container runtime runs the Mash service here: Docker or Podman, with
//! Compose, and whether that Compose can report its progress as events.
use super::Host;
use crate::AppError;
use serde::Serialize;
use std::{ffi::OsString, path::PathBuf, time::Duration};

/// The shortest way to a container runtime with Compose on this system.
const INSTALL_DOCKER: &str = if cfg!(target_os = "macos") {
    "Install Docker Desktop with `brew install --cask docker` or from https://docs.docker.com/desktop/, and open it once."
} else if cfg!(windows) {
    "Install Docker Desktop with `winget install Docker.DockerDesktop` or from https://docs.docker.com/desktop/, and open it once. It runs on WSL 2: if that is not set up, run `wsl --install` in an administrator PowerShell first and restart when Windows asks."
} else {
    "Install Docker Engine with its Compose plugin: https://docs.docker.com/engine/install/"
};
/// On Linux a Docker that answers root but not this user is the usual cause.
const DOCKER_GROUP: &str = if cfg!(target_os = "linux") {
    " If `docker info` says permission denied, add yourself to the docker group with `sudo usermod -aG docker $USER` and sign in again."
} else {
    ""
};
const PROBE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Runtime {
    Docker,
    Podman,
}

impl Runtime {
    pub(super) const fn program(self) -> &'static str {
        match self {
            Self::Docker => "docker",
            Self::Podman => "podman",
        }
    }

    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Podman => "Podman",
        }
    }
}

/// A runtime that answered.
pub(super) struct Found {
    pub(super) runtime: Runtime,
    pub(super) program: PathBuf,
    /// Its Compose takes `--progress json`. Docker Compose does, also behind
    /// `podman compose`; the `podman-compose` program does not.
    pub(super) events: bool,
}

/// A container runtime that answers and has Compose, Docker before Podman.
/// `again` is the command to repeat once one does.
pub(super) async fn runtime(host: &Host, again: &str) -> Result<Found, AppError> {
    let base = std::env::current_dir().unwrap_or_default();
    let mut installed = None;
    for runtime in [Runtime::Docker, Runtime::Podman] {
        let Some(program) = crate::platform::find_program(runtime.program(), &host.path, &base)
        else {
            continue;
        };
        installed.get_or_insert(runtime);
        let answers = |arguments: &'static [&'static str]| {
            let program = program.clone();
            let base = base.clone();
            async move {
                let arguments: Vec<OsString> = arguments.iter().map(Into::into).collect();
                crate::platform::process::run(&program, &arguments, &base, false, PROBE)
                    .await
                    .is_ok_and(|completed| completed.success)
            }
        };
        // Asking for the version in the events format also says whether this
        // Compose has that format.
        let events = answers(&["compose", "--progress", "json", "version"]).await;
        if (events || answers(&["compose", "version"]).await) && answers(&["info"]).await {
            return Ok(Found {
                runtime,
                program,
                events,
            });
        }
    }
    Err(AppError::configuration(match installed {
        None => format!(
            "The Mash service runs in containers, and neither Docker nor Podman is installed. {INSTALL_DOCKER} Then open a new terminal and run `{again}` again."
        ),
        Some(runtime) => format!(
            "{name} is installed but is not answering, or has no Compose. Start {name} (and install its Compose plugin if `{program} compose version` fails), then run `{again}` again.{DOCKER_GROUP}",
            name = runtime.name(),
            program = runtime.program(),
        ),
    }))
}
