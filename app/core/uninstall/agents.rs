//! Disconnecting Mash from the agents `mash init` connected.
use super::{Agent, Connection, Outcome, Removal, Step};
use crate::core::{installation, setup};

/// Each agent whose user settings still name Mash, disconnected through the
/// agent's own CLI: the `undo` commands `mash init` lists. Where that CLI has
/// no command, the step says what to delete by hand. Cursor's two entries
/// were written by Mash itself, so Mash deletes them.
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
            connection.mcp = Some(step(agent, agent.remove_mcp(), apply, Part::Mcp).await);
        }
        if plugin {
            connection.plugin = Some(step(agent, agent.remove_plugin(), apply, Part::Plugin).await);
        }
        connections.push(connection);
    }
    connections
}

#[derive(Clone, Copy)]
enum Part {
    Mcp,
    Plugin,
}

/// Delete one of the two entries `mash init` wrote in Cursor's files: the
/// `mash` server in its `mcp.json`, everything else there kept, or the
/// plugin folder, which is Mash's own.
fn written(part: Part) -> Result<(), String> {
    let missing = "cannot determine the home directory";
    match part {
        Part::Mcp => setup::cursor::unregister(),
        Part::Plugin => {
            let places = installation::cursor_places().ok_or(missing)?;
            let home = directories::BaseDirs::new().ok_or(missing)?;
            super::removal::remove(&places.plugin, home.home_dir())
        }
    }
}

async fn step(agent: Agent, removal: Removal, apply: bool, part: Part) -> Step {
    let outcome = match removal {
        Removal::ByMash(_) | Removal::Command(_) if !apply => Outcome::Planned,
        Removal::ByMash(_) => match crate::blocking(move || Ok(written(part))).await {
            Ok(Ok(())) => Outcome::Removed,
            Ok(Err(message)) => Outcome::Failed { message },
            Err(error) => Outcome::Failed {
                message: error.error.message,
            },
        },
        // Mash never edits an agent's settings itself.
        Removal::ByHand(_) => Outcome::ByHand,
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
