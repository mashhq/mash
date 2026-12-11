//! Finding the agents on this machine and connecting each, the way its own
//! CLI allows.
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::agents::{self, step_in};
use super::{Agent, AgentOutcome, Step, antigravity, cursor, marketplace, opencode};
use crate::core::installation::{self, Registration};

/// Whether `agent` is on this machine for `mash init` to connect: its CLI
/// is found the way a shell would find it or, for Cursor, which Mash
/// connects without one, the editor or its directory is there.
pub fn present(agent: Agent) -> bool {
    agents::which(agent.program()).is_some() || (agent == Agent::Cursor && cursor::installed(None))
}

/// Register the MCP server and plugin with each agent found here. A
/// failure is reported per step; it never stops the others.
pub(super) async fn register(
    command: &[OsString],
    marketplace: &str,
    selected: Option<&[Agent]>,
    only: Option<&std::ffi::OsStr>,
) -> Vec<AgentOutcome> {
    let mut outcomes = Vec::new();
    for kind in Agent::ALL {
        if selected.is_some_and(|agents| !agents.contains(&kind)) {
            continue;
        }
        let program = agents::find(kind.program(), only).await;
        let (mcp, plugin, note) = match (kind, program) {
            (Agent::Cursor, cli) => {
                let only = only.map(std::ffi::OsStr::to_os_string);
                let found = cli.is_some()
                    || crate::blocking(move || Ok(cursor::installed(only.as_deref())))
                        .await
                        .unwrap_or(false);
                if !found {
                    continue;
                }
                cursor::connect(cli.as_deref(), command).await
            }
            (_, None) => continue,
            (_, Some(program)) => {
                let (mcp, plugin) = match kind {
                    Agent::Opencode => opencode::connect(&program, command, marketplace).await,
                    Agent::Antigravity => antigravity::connect(&program, command).await,
                    // Cursor was matched above; the rest have a marketplace.
                    _ => marketplace::connect(&program, kind, command, marketplace).await,
                };
                (mcp, plugin, None)
            }
        };
        let files = crate::blocking(move || Ok(installation::edited_files(kind)))
            .await
            .unwrap_or_default();
        outcomes.push(AgentOutcome {
            agent: kind,
            mcp,
            plugin,
            files,
            undo: [kind.remove_mcp().text(), kind.remove_plugin().text()],
            note,
        });
    }
    outcomes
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
    flags: &[&str],
) -> Step {
    let registration = crate::blocking(move || Ok(installation::registration(kind)))
        .await
        .unwrap_or(Registration::Unknown);
    let mut add: Vec<OsString> = ["mcp", "add"].map(OsString::from).to_vec();
    add.extend(flags.iter().map(OsString::from));
    add.extend(["mash", "--"].map(OsString::from));
    add.extend(command.iter().cloned());
    match registration {
        // `mcp add` replaces the entry, so there is nothing to remove first.
        Registration::Stale { command: stale } | Registration::Pinned { command: stale } => {
            match step_in(program, &add, home).await {
                Step::Done { command } => Step::Replaced { stale, command },
                Step::Failed { command, message } => Step::Stale {
                    stale,
                    command,
                    message,
                },
                other => other,
            }
        }
        Registration::Current | Registration::Unknown if registered => Step::AlreadyPresent,
        Registration::Current | Registration::Unknown => step_in(program, &add, home).await,
    }
}
