//! Connecting one agent, the way its own CLI allows.
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::agents::step_in;
use super::{Agent, Step, antigravity, marketplace, opencode};
use crate::core::installation::{self, Registration};

/// Register `command` as `kind`'s MCP server and connect Mash's plugin; the
/// steps are the MCP registration and the plugin.
pub(super) async fn connect(
    kind: Agent,
    program: &Path,
    command: &[OsString],
    marketplace: &str,
) -> (Step, Step) {
    match kind {
        Agent::ClaudeCode | Agent::Codex | Agent::Copilot => {
            marketplace::connect(program, kind, command, marketplace).await
        }
        Agent::Opencode => opencode::connect(program, command).await,
        Agent::Antigravity => antigravity::connect(program, command).await,
    }
}

/// The home directory, where an agent CLI is run so that a project's own
/// settings in Mash's working directory are never what its commands act on.
pub(super) fn home() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|directories| directories.home_dir().to_path_buf())
}

/// Register `command` with an agent whose CLI has no `mcp get`, and whose
/// `mcp add` replaces an entry: `OpenCode` and Antigravity. What is already
/// registered is read from the agent's own settings; `registered` says
/// whether they hold an entry at all.
pub(super) async fn register_by_adding(
    kind: Agent,
    program: &Path,
    command: &[OsString],
    registered: bool,
    home: Option<&Path>,
) -> Step {
    let registration = crate::blocking(move || Ok(installation::registration(kind)))
        .await
        .unwrap_or(Registration::Unknown);
    let mut add: Vec<OsString> = ["mcp", "add", "mash", "--"].map(OsString::from).to_vec();
    add.extend(command.iter().cloned());
    match registration {
        // `mcp add` replaces the entry, so there is nothing to remove first.
        Registration::Stale { command: stale } => match step_in(program, &add, home).await {
            Step::Done { command } => Step::Replaced { stale, command },
            Step::Failed { command, message } => Step::Stale {
                stale,
                command,
                message,
            },
            other => other,
        },
        Registration::Current | Registration::Unknown if registered => Step::AlreadyPresent,
        Registration::Current | Registration::Unknown => step_in(program, &add, home).await,
    }
}
