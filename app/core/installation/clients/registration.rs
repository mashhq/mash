//! Whether an agent's user-level Mash registration starts this Mash the
//! way `mash init` would register it.
use super::{
    Agent, ClaudeMcp, Codex, Environment, antigravity, claude_mcp_path, copilot, cursor,
    executable, is_stdio, opencode, read,
};
use std::path::{Path, PathBuf};

/// The user-level Mash MCP registration `mash init` finds for an agent.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::core) enum Registration {
    /// This Mash binary.
    Current,
    /// Its command is missing, not executable, or another binary.
    Stale { command: String },
    /// This binary, but by the path of its own build folder rather than
    /// the link its installation keeps current: the next upgrade would
    /// leave the connection on this build. `init` replaces it.
    Pinned { command: String },
    /// Absent from user settings, or not resolvable without the agent's own
    /// environment expansion; `init` leaves it as it is.
    Unknown,
}

/// The user-level Mash registration `mash init` would leave in place, or
/// the command of one it must replace.
pub(in crate::core::installation) fn registration(
    environment: &Environment,
    agent: Agent,
) -> Registration {
    let server = match agent {
        Agent::Codex => read::<Codex>(&environment.codex.join("config.toml"))
            .ok()
            .flatten()
            .and_then(|config| config.mcp_servers.get("mash").cloned()),
        Agent::ClaudeCode => read::<ClaudeMcp>(&claude_mcp_path(environment))
            .ok()
            .flatten()
            .and_then(|config| config.mcp_servers.get("mash").cloned()),
        Agent::Copilot => copilot::server(environment),
        Agent::Opencode => opencode::server(environment),
        Agent::Antigravity => antigravity::server(environment),
        Agent::Cursor => cursor::server(environment),
    };
    let Some(server) = server else {
        return Registration::Unknown;
    };
    if !is_stdio(agent, &server)
        || server.cwd.is_some()
        || server
            .command
            .as_deref()
            .is_some_and(|command| command.contains('$'))
    {
        return Registration::Unknown;
    }
    let command = server.command.clone().unwrap_or_default();
    let launch_environment = Environment {
        path: server
            .env
            .get("PATH")
            .map_or_else(|| environment.path.clone(), Into::into),
        ..environment.clone()
    };
    let found = (!command.is_empty())
        .then(|| executable(&command, &launch_environment))
        .flatten();
    let current = std::env::current_exe().and_then(std::fs::canonicalize).ok();
    judge(
        command,
        found.as_deref(),
        current.as_deref(),
        crate::runtime::stable_launcher().as_deref(),
    )
}

/// How a registered `command`, found at `found`, relates to this Mash at
/// `current` (resolved), whose installation keeps `launcher` current when
/// this is a build in a folder of its own.
fn judge(
    command: String,
    found: Option<&Path>,
    current: Option<&Path>,
    launcher: Option<&Path>,
) -> Registration {
    let registered: Option<PathBuf> = found.and_then(|path| std::fs::canonicalize(path).ok());
    match (registered, current) {
        // This build, but by its own path: the next upgrade leaves the
        // connection on it.
        (Some(registered), Some(current))
            if registered == current
                && launcher.is_some_and(|launcher| found != Some(launcher)) =>
        {
            Registration::Pinned { command }
        }
        (Some(registered), Some(current)) if registered == current => Registration::Current,
        // This binary's own path is unknown, so any working command stays.
        (Some(_), None) => Registration::Unknown,
        _ => Registration::Stale { command },
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{Registration, judge};

    #[test]
    fn a_build_registered_by_its_own_path_is_pinned_when_a_link_stands_for_it() {
        let root = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(root.path()).unwrap();
        let build = root.join("lib/mash/831ad85c/mash");
        std::fs::create_dir_all(build.parent().unwrap()).unwrap();
        std::fs::write(&build, "a build").unwrap();
        let link = root.join("bin/mash");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&build, &link).unwrap();
        let command = |path: &std::path::Path| path.display().to_string();

        assert_eq!(
            judge(command(&build), Some(&build), Some(&build), Some(&link)),
            Registration::Pinned {
                command: command(&build)
            }
        );
        assert_eq!(
            judge(command(&link), Some(&link), Some(&build), Some(&link)),
            Registration::Current,
            "the link itself"
        );
        assert_eq!(
            judge(command(&build), Some(&build), Some(&build), None),
            Registration::Current,
            "no link stands for this build: its own path is the stable one"
        );
        let missing = root.join("lib/mash/2f9ef4d9/mash");
        assert_eq!(
            judge(command(&missing), None, Some(&build), Some(&link)),
            Registration::Stale {
                command: command(&missing)
            }
        );
    }
}
