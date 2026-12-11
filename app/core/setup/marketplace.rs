//! Connecting an agent whose CLI has `mcp get`, `mcp remove` and a plugin
//! marketplace: Claude Code, Codex and GitHub Copilot CLI.
use std::ffi::OsString;
use std::path::Path;

use super::agents::{display, run, step};
use super::{Agent, Step};
use crate::core::installation::{self, Registration};

/// Register `command` as the MCP server and install mash@mash from
/// `marketplace`; the steps are the MCP registration and the plugin.
pub(super) async fn connect(
    program: &Path,
    kind: Agent,
    command: &[OsString],
    marketplace: &str,
) -> (Step, Step) {
    let install = if kind == Agent::Codex {
        "add"
    } else {
        "install"
    };
    let mut add: Vec<OsString> = ["mcp", "add"].map(OsString::from).to_vec();
    if kind == Agent::ClaudeCode {
        add.extend(["--scope", "user"].map(OsString::from));
    }
    add.extend(["mash", "--"].map(OsString::from));
    add.extend(command.iter().cloned());
    let mcp = if run(program, &["mcp", "get", "mash"]).await.is_ok() {
        let registration = crate::blocking(move || Ok(installation::registration(kind)))
            .await
            .unwrap_or(Registration::Unknown);
        match registration {
            Registration::Stale { command: stale } | Registration::Pinned { command: stale } => {
                replace(program, kind, stale, &add).await
            }
            Registration::Current | Registration::Unknown => Step::AlreadyPresent,
        }
    } else {
        step(program, &add).await
    };
    let plugin = if crate::blocking(move || Ok(installation::plugin_current(kind)))
        .await
        .unwrap_or(false)
    {
        Step::AlreadyPresent
    } else {
        // An existing marketplace makes `add` fail; installing then still
        // works. When installing fails too, the marketplace error is
        // usually the cause (no network, for example), so report both.
        let added = run(program, &["plugin", "marketplace", "add", marketplace]).await;
        match step(
            program,
            &["plugin", install, "mash@mash"].map(OsString::from),
        )
        .await
        {
            // When adding the marketplace failed too, the retry repeats
            // both steps: installing alone fails without it.
            Step::Failed { command, message } => match added {
                Err(cause) => Step::Failed {
                    command: format!(
                        "{} && {command}",
                        display(
                            program,
                            &["plugin", "marketplace", "add", marketplace].map(OsString::from)
                        )
                    ),
                    message: format!(
                        "{message} (adding the {marketplace} marketplace failed first: {cause})"
                    ),
                },
                Ok(()) => Step::Failed { command, message },
            },
            done => done,
        }
    };
    (mcp, plugin)
}

/// Remove a registration whose executable is missing, another binary or
/// this build by its own folder, then add this one through the agent's own CLI.
async fn replace(program: &Path, agent: Agent, stale: String, add: &[OsString]) -> Step {
    let mut remove: Vec<OsString> = ["mcp", "remove"].map(OsString::from).to_vec();
    if agent == Agent::ClaudeCode {
        remove.extend(["--scope", "user"].map(OsString::from));
    }
    remove.push("mash".into());
    let both = format!("{} && {}", display(program, &remove), display(program, add));
    if let Err(message) = run(program, &remove).await {
        return Step::Stale {
            stale,
            command: both,
            message,
        };
    }
    match step(program, add).await {
        Step::Done { command } => Step::Replaced { stale, command },
        failed => failed,
    }
}
