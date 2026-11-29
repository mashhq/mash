//! Cursor: the `mash` server in `~/.cursor/mcp.json`, and the copy of
//! Mash's plugin in `~/.cursor/plugins/local/mash`.
//!
//! Both are written by `mash init` itself (`setup/cursor.rs`), because
//! Cursor's CLI has no command for either; here they are only read. The
//! copy carries the bundle's marker, so it is judged like Antigravity's.
//! Which servers Cursor has approved is not in a documented file, so an
//! entry that is present is reported with how to approve it. Cursor's CLI
//! is not needed for any of this, and its absence is not a finding.
use super::clients::{Server, inspect_server, settings};
use super::{Client, Component, Environment, State, plugin, read};
use crate::core::setup::bundle::{self, Condition, Kind};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const REPAIR: &str = "Run `mash init`, then restart Cursor.";
const APPROVAL: &str = " Cursor loads a user-level server only once it is approved, which Mash cannot read: if Cursor shows mash as needing approval, run `cursor-agent mcp enable mash` or approve it in Cursor's settings.";
/// The hooks Mash's plugin defines, and the script each runs.
const HOOKS: [(&str, &str); 2] = [
    ("sessionStart", "session_start.py"),
    ("postToolUse", "file_context.py"),
];

/// The part of `mcp.json` Mash reads: its own server. Other servers are
/// not parsed, so whatever shape they have cannot fail the report.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpConfig {
    mcp_servers: Option<Servers>,
}

#[derive(Default, Deserialize)]
struct Servers {
    mash: Option<Server>,
}

/// A plugin's `hooks/hooks.json`: each event's handlers.
#[derive(Deserialize)]
struct HookFile {
    hooks: BTreeMap<String, Vec<Handler>>,
}

#[derive(Deserialize)]
struct Handler {
    command: Option<String>,
}

/// Where Mash's two entries in Cursor's own files are.
pub(in crate::core) struct Places {
    /// `~/.cursor`.
    pub(in crate::core) root: PathBuf,
    /// `~/.cursor/mcp.json`.
    pub(in crate::core) mcp: PathBuf,
    /// `~/.cursor/plugins/local/mash`, Cursor's folder for a local plugin.
    pub(in crate::core) plugin: PathBuf,
}

pub(super) fn places(environment: &Environment) -> Places {
    Places {
        root: environment.cursor.clone(),
        mcp: environment.cursor.join("mcp.json"),
        plugin: environment
            .cursor
            .join("plugins")
            .join("local")
            .join("mash"),
    }
}

pub(super) fn inspect(client: &mut Client, environment: &Environment) {
    let places = places(environment);
    let config: McpConfig = settings(client, &places.mcp);
    let server = config.mcp_servers.and_then(|servers| servers.mash);
    let present = places.plugin.is_dir();
    client.expected |= server.is_some() || present;
    if present {
        inspect_plugin(client, environment, &places.plugin);
    } else {
        client.add(
            Component::Plugin,
            State::Missing,
            Some(&places.plugin),
            "Cursor has no copy of the Mash plugin.",
            Some(&plugin::remedy(client.agent)),
        );
    }
    inspect_server(client, server.as_ref(), &places.mcp, environment);
    if let Some(finding) = client
        .findings
        .iter_mut()
        .find(|finding| finding.component == Component::Mcp && finding.state == State::Present)
    {
        finding.message.push_str(APPROVAL);
    }
}

/// Cursor's copy of the plugin: whether it is the one this binary writes,
/// and whether the skills and the scripts its hooks run are there.
fn inspect_plugin(client: &mut Client, environment: &Environment, root: &Path) {
    let (state, message) = match bundle::condition(Kind::Cursor, root) {
        Condition::Current => (
            State::Present,
            "Cursor's copy of the Mash plugin matches this CLI.",
        ),
        Condition::Stale => (
            State::Outdated,
            "Cursor's copy of the Mash plugin was written by a Mash with a different plugin.",
        ),
        Condition::Incomplete | Condition::Missing => (
            State::Missing,
            "Cursor's copy of the Mash plugin has lost files since it was written.",
        ),
    };
    let attention = state != State::Present;
    client.add(
        Component::Plugin,
        state,
        Some(root),
        message,
        attention.then_some(REPAIR),
    );
    let skill = root.join("skills").join("mash-history").join("SKILL.md");
    let readable = plugin::readable_file(&skill);
    client.add(
        Component::Skill,
        if readable {
            State::Present
        } else {
            State::Missing
        },
        Some(&skill),
        if readable {
            "mash-history skill file is readable."
        } else {
            "mash-history skill file is missing, empty or unreadable."
        },
        (!readable).then_some(REPAIR),
    );
    hooks(client, environment, root);
}

fn hooks(client: &mut Client, environment: &Environment, root: &Path) {
    let definition = root.join("hooks").join("hooks.json");
    plugin::hook_dependencies(client, root, environment, &definition);
    let events = match read::<HookFile>(&definition) {
        Ok(file) => file.map_or_default(|file| file.hooks),
        Err(message) => {
            client.add(
                Component::Hooks,
                State::Invalid,
                Some(&definition),
                message,
                Some(REPAIR),
            );
            return;
        }
    };
    for (event, script) in HOOKS {
        let defined = events.get(event).into_iter().flatten().any(|handler| {
            handler
                .command
                .as_deref()
                .is_some_and(|command| command.ends_with(script))
        });
        let path = root.join("hooks").join(script);
        if defined && plugin::readable_file(&path) {
            client.add(
                Component::Hooks,
                State::Present,
                Some(&path),
                &format!("{event} command and script found; hook execution has not been tested."),
                None,
            );
        } else {
            client.add(
                Component::Hooks,
                State::Missing,
                Some(&path),
                &format!("{event} command or script is missing."),
                Some(REPAIR),
            );
        }
    }
}

/// The file and the folder `mash init` writes in Cursor's directory, and
/// the folder under Mash's own that the second is a copy of.
pub(super) fn edited_files(environment: &Environment) -> Vec<PathBuf> {
    let places = places(environment);
    vec![places.mcp, places.plugin, environment.cursor_bundle.clone()]
}

/// Whether Cursor's files hold a Mash MCP server and a copy of the Mash
/// plugin.
pub(super) fn connection(environment: &Environment) -> (bool, bool) {
    (
        server(environment).is_some(),
        std::fs::symlink_metadata(places(environment).plugin).is_ok(),
    )
}

/// The user-level Mash MCP server.
pub(super) fn server(environment: &Environment) -> Option<Server> {
    read::<McpConfig>(&places(environment).mcp)
        .ok()
        .flatten()
        .and_then(|config| config.mcp_servers)
        .and_then(|servers| servers.mash)
}

#[cfg(test)]
mod tests;
