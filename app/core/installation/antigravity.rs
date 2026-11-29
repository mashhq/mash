//! Antigravity, through its `agy` CLI: the MCP registration, and the copy of
//! Mash's plugin that `agy plugin install` made.
//!
//! Everything is under `~/.gemini/config`, as agy 1.5.19 writes it:
//! `mcp_config.json` holds `mcpServers.mash` (`agy mcp add`),
//! `plugins/mash/` is the installed copy of the folder Mash wrote, marker
//! included, and `config.json` holds `plugins.mash.enabled` once
//! `agy plugin disable` or `enable` has run. Mash only reads them. Whether a
//! workspace can override a user-level server is not something the CLI
//! shows, so no project override is looked for.
use super::clients::{Server, inspect_server, settings};
use super::{Client, Component, Environment, State, plugin, read};
use crate::core::setup::bundle::{self, Condition, Kind};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const REPAIR: &str = "Run `mash init`, then restart Antigravity.";
/// The hooks Mash's plugin defines, and the script each runs.
const HOOKS: [(&str, &str); 3] = [
    ("SessionStart", "session_start.py"),
    ("PreInvocation", "prompt_recall.py"),
    ("PostToolUse", "file_context.py"),
];

/// `mcp_config.json`. Removing the last server leaves an empty object.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct McpConfig {
    mcp_servers: Option<BTreeMap<String, Server>>,
}

/// The keys Mash reads from `config.json`.
#[derive(Default, Deserialize)]
struct Settings {
    plugins: Option<BTreeMap<String, Switch>>,
}

#[derive(Deserialize)]
struct Switch {
    enabled: Option<bool>,
}

/// A plugin's `hooks.json`: a named group, then each event's handlers.
type HookFile = BTreeMap<String, BTreeMap<String, Vec<Handler>>>;

/// A command, or for an event with a matcher the commands under it.
#[derive(Deserialize)]
struct Handler {
    #[serde(rename = "type")]
    kind: Option<String>,
    command: Option<String>,
    #[serde(default)]
    hooks: Vec<Handler>,
}

impl Handler {
    fn runs(&self, script: &str) -> bool {
        let own = self.kind.as_deref() == Some("command")
            && self
                .command
                .as_deref()
                .is_some_and(|command| command.ends_with(script));
        own || self.hooks.iter().any(|handler| handler.runs(script))
    }
}

fn mcp_path(environment: &Environment) -> PathBuf {
    environment.antigravity.join("mcp_config.json")
}

/// Where `agy plugin install` puts a plugin named `mash`.
fn installed(environment: &Environment) -> PathBuf {
    environment.antigravity.join("plugins").join("mash")
}

pub(super) fn inspect(client: &mut Client, environment: &Environment) {
    let mcp_path = mcp_path(environment);
    let config: McpConfig = settings(client, &mcp_path);
    let server = config
        .mcp_servers
        .and_then(|mut servers| servers.remove("mash"));
    let root = installed(environment);
    let present = root.is_dir();
    client.expected |= server.is_some() || present;
    if present {
        inspect_plugin(client, environment, &root);
    } else {
        client.add(
            Component::Plugin,
            State::Missing,
            Some(&root),
            "Antigravity has no installed Mash plugin.",
            Some(&plugin::remedy(client.agent)),
        );
    }
    inspect_server(client, server.as_ref(), &mcp_path, environment);
}

/// Antigravity's copy of the plugin: whether it is the one this binary
/// writes, whether it is switched off, and whether the skills and the
/// scripts its hooks run are there.
fn inspect_plugin(client: &mut Client, environment: &Environment, root: &Path) {
    let (state, message) = match bundle::condition(Kind::Antigravity, root) {
        Condition::Current => (
            State::Present,
            "Antigravity's copy of the Mash plugin matches this CLI.",
        ),
        Condition::Stale => (
            State::Outdated,
            "Antigravity's copy of the Mash plugin was installed by a Mash with a different plugin.",
        ),
        Condition::Incomplete | Condition::Missing => (
            State::Missing,
            "Antigravity's copy of the Mash plugin has lost files since it was installed.",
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
    let path = environment.antigravity.join("config.json");
    let switches: Settings = settings(client, &path);
    let disabled = switches
        .plugins
        .and_then(|mut plugins| plugins.remove("mash"))
        .is_some_and(|switch| switch.enabled == Some(false));
    if disabled {
        client.add(
            Component::Plugin,
            State::Disabled,
            Some(&path),
            "The Mash plugin is disabled in Antigravity.",
            Some("Run `agy plugin enable mash`, then restart Antigravity."),
        );
    }
    let skill = root.join("skills/mash-history/SKILL.md");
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
    let definition = root.join("hooks.json");
    plugin::hook_dependencies(client, root, environment, &definition);
    let groups = match read::<HookFile>(&definition) {
        Ok(groups) => groups.unwrap_or_default(),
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
        let defined = groups
            .values()
            .filter_map(|events| events.get(event))
            .flatten()
            .any(|handler| handler.runs(script));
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

/// The file and the plugins directory `agy` edits, and the folder
/// `mash init` writes for it to copy.
pub(super) fn edited_files(environment: &Environment) -> Vec<PathBuf> {
    vec![
        mcp_path(environment),
        environment.antigravity.join("plugins"),
        environment.antigravity_bundle.clone(),
    ]
}

/// Whether Antigravity holds a Mash MCP registration and an installed Mash
/// plugin.
pub(super) fn connection(environment: &Environment) -> (bool, bool) {
    (
        server(environment).is_some(),
        installed(environment).is_dir(),
    )
}

/// The user-level Mash MCP registration.
pub(super) fn server(environment: &Environment) -> Option<Server> {
    read::<McpConfig>(&mcp_path(environment))
        .ok()
        .flatten()
        .and_then(|config| config.mcp_servers)
        .and_then(|mut servers| servers.remove("mash"))
}

/// Whether the installed copy is the plugin this binary writes.
pub(super) fn plugin_current(environment: &Environment) -> bool {
    bundle::condition(Kind::Antigravity, &installed(environment)) == Condition::Current
}

#[cfg(test)]
mod tests;
