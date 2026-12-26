//! Service setup and the steps each connected agent still needs.
use super::{AgentOutcome, Step};
use crate::config::{PluginSource, Removal};

/// Agent registration can complete before the service is available.
pub(super) const CONNECT_NOW: &str =
    "To connect your agents now and index later, run `mash init --no-index`.";

pub(super) fn index_later() -> String {
    "Run `mash index` when your Mash service is running. For setup with Docker Compose, see https://ragabond.ai/installation/".to_owned()
}

/// What each agent still needs after registration, and whether to restart.
pub(super) fn agent_next_steps(agents: &[AgentOutcome]) -> Vec<String> {
    let mut steps = Vec::new();
    for agent in agents {
        let name = agent.agent.as_str();
        if let Step::Failed { command, .. } = &agent.mcp {
            steps.push(format!(
                "{name}: the Mash MCP server was not registered, so this agent cannot search history yet; fix the error above, then rerun `mash init` or run `{command}`."
            ));
        } else if let Step::Stale { stale, command, .. } = &agent.mcp {
            steps.push(format!(
                "{name}: the Mash MCP registration runs {stale}, which is missing or is not this Mash binary, and could not be replaced (see the error above). Run `{command}`, then restart the agent."
            ));
        } else if let Step::Failed { command, .. } = &agent.plugin {
            steps.push(match agent.agent.install_plugin() {
                PluginSource::Marketplace(_) => format!(
                    "{name}: the Mash MCP server is registered, but the mash@mash plugin (history skill and session hooks) was not installed; when online, rerun `mash init` or run `{command}`."
                ),
                PluginSource::Bundled => format!(
                    "{name}: the Mash MCP server is registered, but Mash's plugin (skills and session recall) was not connected; fix the error above, then rerun `mash init` or run `{command}`."
                ),
            });
        }
        steps.extend(agent.note.clone());
    }
    if agents
        .iter()
        .any(|agent| !matches!(agent.mcp, Step::Failed { .. } | Step::Stale { .. }))
    {
        steps.push("Restart your agents so they load Mash.".to_owned());
    }
    steps
}

/// How to take back what `init` added to these agents.
pub(super) fn undo(agents: &[AgentOutcome]) -> &'static str {
    let by_hand = |agent: &AgentOutcome| {
        [agent.agent.remove_mcp(), agent.agent.remove_plugin()]
            .iter()
            .any(|removal| matches!(removal, Removal::ByHand(_) | Removal::ByMash(_)))
    };
    if agents.iter().all(by_hand) {
        "follow each agent's `undo` steps (its CLI has no command for them)"
    } else if agents.iter().any(by_hand) {
        "run each agent's `undo` commands (where an agent's CLI has none, `undo` says what to delete by hand)"
    } else {
        "run each agent's `undo` commands"
    }
}
