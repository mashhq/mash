//! What to do about an agent whose CLI is not on PATH.
use super::Agent;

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
