//! Disconnecting Mash from the agents `mash init` connected.
use super::{Agent, Connection, Outcome, Removal, Step};
use crate::core::{installation, setup};

/// Each agent whose user settings still name Mash, disconnected through the
/// agent's own CLI: the `undo` commands `mash init` lists. Where that CLI has
/// no command, the step says what to delete by hand.
pub(super) async fn agents(apply: bool) -> Vec<Connection> {
    let mut connections = Vec::new();
    for agent in Agent::ALL {
        let (mcp, plugin) = crate::blocking(move || Ok(installation::connection(agent)))
            .await
            .unwrap_or((false, false));
        if !mcp && !plugin {
            continue;
        }
        let mut connection = Connection {
            agent,
            mcp: None,
            plugin: None,
        };
        if mcp {
            connection.mcp = Some(step(agent, agent.remove_mcp(), apply).await);
        }
        if plugin {
            connection.plugin = Some(step(agent, agent.remove_plugin(), apply).await);
        }
        connections.push(connection);
    }
    connections
}

async fn step(agent: Agent, removal: Removal, apply: bool) -> Step {
    let outcome = match removal {
        // Mash never edits an agent's settings itself.
        Removal::ByHand(_) => Outcome::ByHand,
        Removal::Command(_) if !apply => Outcome::Planned,
        Removal::Command(command) => match setup::which(agent.program()) {
            Some(program) => {
                let arguments: Vec<&str> = command.split_whitespace().skip(1).collect();
                match setup::run(&program, &arguments).await {
                    Ok(()) => Outcome::Removed,
                    Err(message) => Outcome::Failed { message },
                }
            }
            None => Outcome::Failed {
                message: format!(
                    "`{}` was not found on PATH, so its settings still name Mash; run the command where it is installed",
                    agent.program()
                ),
            },
        },
    };
    Step { removal, outcome }
}
