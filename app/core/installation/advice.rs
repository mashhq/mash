//! What to do about an agent that cannot reach Mash: its CLI is not on
//! PATH, it has no registration, or the one it has runs nothing.
use super::{Agent, Client, Component, Expectation, State};
use crate::config::Removal;
use std::path::Path;

/// How to get the CLI `mash init` connects `agent` through.
pub(super) fn install_cli(agent: Agent) -> String {
    let command = agent.program();
    // `agy` is the Antigravity CLI; the app and the IDE do not bring it.
    let name = match agent {
        Agent::Antigravity => agent.display_name(),
        _ => command,
    };
    format!(
        "Install the {name} CLI and make `{command}` available on PATH, then run `mash init`. CLI search and the dashboard work without this integration."
    )
}

/// `register` is the agent CLI's command or, for Cursor, which has none,
/// the entry `mash init` writes.
pub(super) fn missing_registration(client: &mut Client, path: &Path, register: &str) {
    client.probe_skipped = Some("Skipped: there is no user-level Mash MCP registration.");
    let by_command = client.agent.connects_through_cli();
    if client.expectation == Expectation::Recorded {
        client.add(
            Component::Mcp,
            State::Missing,
            Some(path),
            "`mash init` connected this agent, but its user-level Mash MCP registration is missing.",
            Some(&if by_command {
                format!("Run `{register}`, then restart the agent.")
            } else {
                "Run `mash init`, then restart the agent.".to_owned()
            }),
        );
    } else {
        client.add(
            Component::Mcp,
            State::Missing,
            Some(path),
            "No user-level Mash MCP registration found.",
            Some(&if by_command {
                format!(
                    "Run `mash init`, or register it yourself: `{register}`. Then restart the agent."
                )
            } else {
                format!("Run `mash init`, or add it yourself: {register}. Then restart the agent.")
            }),
        );
    }
}

pub(super) fn missing_executable(client: &mut Client, path: &Path, command: &str, register: &str) {
    client.probe_skipped = Some("Skipped: the registered MCP executable does not exist.");
    client.add(
        Component::Mcp,
        State::Missing,
        Some(path),
        &format!(
            "Registered MCP command {command} does not exist or is not executable on this CLI's PATH."
        ),
        Some(&match client.agent.remove_mcp() {
            Removal::Command(remove) => format!(
                "Run `{remove} && {register}`, then restart the agent. Rerunning `mash init` also replaces it."
            ),
            Removal::ByHand(_) => format!(
                "Run `{register}`, which replaces the entry, then restart the agent. Rerunning `mash init` also replaces it."
            ),
            Removal::ByMash(_) => {
                "Run `mash init`, which replaces the entry, then restart the agent.".to_owned()
            }
        }),
    );
}
