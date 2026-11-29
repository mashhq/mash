//! `OpenCode`: its global config, and the plugin folder Mash writes for it.
//!
//! The config is `opencode.json` or `opencode.jsonc` (JSON with comments and
//! trailing commas) under `$XDG_CONFIG_HOME/opencode`, `~/.config/opencode`
//! by default. `OpenCode` reads both, the `.jsonc` over the `.json`, and joins
//! their `plugins` lists. `opencode mcp add --global` writes
//! `mcp.servers.mash`, and `opencode plugin add` installs Mash's package from
//! the repository and names it under `plugins`; Mash only reads them. That
//! package runs the skills and scripts of the folder Mash writes.
//!
//! `OpenCode` 1 wrote `mcp.mash`, which 2 still reads, and so does this. Its
//! `plugin` list, of folders for another plugin API, is not looked at.
use super::clients::{Server, inspect_server, project_override};
use super::{Client, Component, Environment, State, plugin, read_bytes};
use crate::core::setup::bundle::{self, Condition, Kind};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod jsonc;

/// In the order `OpenCode` reads them: a later file's `mcp.mash` wins.
const FILES: [&str; 2] = ["opencode.json", "opencode.jsonc"];
const REPAIR: &str = "Run `mash init`, then restart OpenCode.";

/// The keys Mash reads from `OpenCode`'s config, which also holds provider
/// settings under other keys.
#[derive(Default, Deserialize)]
struct Config {
    #[serde(default)]
    mcp: Mcp,
    /// Packages and folders.
    #[serde(default)]
    plugins: Vec<Plugin>,
}

/// `mcp` holds servers by name in `OpenCode` 1, and in `OpenCode` 2 a
/// `servers` table beside settings such as `timeout`.
#[derive(Default, Deserialize)]
struct Mcp {
    #[serde(default)]
    servers: BTreeMap<String, McpServer>,
    #[serde(flatten)]
    named: BTreeMap<String, Named>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Named {
    Server(McpServer),
    Other(serde::de::IgnoredAny),
}

impl Mcp {
    /// The registration called `name`: `OpenCode` 2's place first, which
    /// that version prefers.
    fn take(&mut self, name: &str) -> Option<McpServer> {
        if let Some(server) = self.servers.remove(name) {
            return Some(server);
        }
        match self.named.remove(name) {
            Some(Named::Server(server)) => Some(server),
            _ => None,
        }
    }

    fn names(&self, name: &str) -> bool {
        self.servers.contains_key(name) || matches!(self.named.get(name), Some(Named::Server(_)))
    }
}

#[derive(Clone, Default, Deserialize)]
struct McpServer {
    #[serde(rename = "type")]
    transport: Option<String>,
    /// The program and its arguments, in one list.
    #[serde(default)]
    command: Vec<String>,
    #[serde(default)]
    environment: BTreeMap<String, String>,
    enabled: Option<bool>,
    /// `OpenCode` 2's inverse of `enabled`.
    disabled: Option<bool>,
    url: Option<String>,
}

/// A plugin is named by a package or a path, or by an object holding the
/// package and its options.
#[derive(Deserialize)]
#[serde(untagged)]
enum Plugin {
    Named(String),
    Package { package: String },
    Other(serde::de::IgnoredAny),
}

impl Plugin {
    fn name(&self) -> Option<&str> {
        match self {
            Self::Named(name) | Self::Package { package: name } => Some(name),
            Self::Other(_) => None,
        }
    }
}

/// Where Mash's `OpenCode` package is in a repository, as the end of the
/// specification `opencode plugin add` is given and then lists.
pub(in crate::core) const PACKAGE: &str = "::path:plugins/mash/opencode";

impl McpServer {
    fn into_server(self) -> Server {
        let mut command = self.command.into_iter();
        Server {
            command: command.next(),
            args: command.collect(),
            env: self.environment,
            enabled: self.enabled.or(self.disabled.map(|disabled| !disabled)),
            url: self.url,
            transport: self.transport,
            ..Server::default()
        }
    }
}

/// What the global config says about Mash, from the files that exist.
struct Global {
    /// The Mash registration and the file holding it.
    server: Option<(McpServer, PathBuf)>,
    /// Whether `plugins` names Mash's package.
    listed: bool,
    /// The file `opencode mcp add --global` and `opencode plugin add` write to.
    path: PathBuf,
    /// Files that could not be read, and why.
    unreadable: Vec<(PathBuf, &'static str)>,
}

fn read_config(path: &Path) -> Result<Option<Config>, &'static str> {
    let Some(bytes) = read_bytes(path)? else {
        return Ok(None);
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| "Settings file is not UTF-8.")?;
    serde_json::from_str(&jsonc::to_json(text))
        .map(Some)
        .map_err(|_| "Invalid or unsupported JSON settings; inspect the file in the agent client.")
}

fn global(environment: &Environment) -> Global {
    let mut found = Global {
        server: None,
        listed: false,
        // With no config yet, OpenCode creates `opencode.json`.
        path: environment.opencode.join(FILES[0]),
        unreadable: Vec::new(),
    };
    let mut existing = None;
    for file in FILES {
        let path = environment.opencode.join(file);
        match read_config(&path) {
            Ok(Some(mut config)) => {
                existing.get_or_insert_with(|| path.clone());
                found.listed |= config
                    .plugins
                    .iter()
                    .any(|entry| entry.name().is_some_and(|name| name.ends_with(PACKAGE)));
                if let Some(server) = config.mcp.take("mash") {
                    found.server = Some((server, path));
                }
            }
            Ok(None) => {}
            Err(message) => {
                existing.get_or_insert_with(|| path.clone());
                found.unreadable.push((path, message));
            }
        }
    }
    if let Some(path) = existing {
        found.path = path;
    }
    found
}

pub(super) fn inspect(client: &mut Client, environment: &Environment) {
    let global = global(environment);
    for (path, message) in &global.unreadable {
        client.add(
            Component::Configuration,
            State::Invalid,
            Some(path),
            message,
            Some("Repair the agent settings file, then rerun mash status --installation."),
        );
    }
    client.expected |= global.server.is_some() || global.listed;
    if global.listed {
        inspect_bundle(client, environment);
    } else {
        client.add(
            Component::Plugin,
            State::Missing,
            Some(&global.path),
            "OpenCode's config does not list Mash's package.",
            Some(&plugin::remedy(client.agent)),
        );
    }
    let (server, path) = match global.server {
        Some((server, path)) => (Some(server.into_server()), path),
        None => (None, global.path),
    };
    inspect_server(client, server.as_ref(), &path, environment);
    for file in FILES {
        let path = environment.cwd.join(file);
        if path.parent() == Some(&environment.opencode) {
            continue;
        }
        match read_config(&path) {
            Ok(Some(project)) if project.mcp.names("mash") => {
                project_override(client, &path);
            }
            Err(message) => {
                client.add(
                    Component::Configuration,
                    State::Unverified,
                    Some(&path),
                    message,
                    Some("Check the project's OpenCode config."),
                );
                client.launch = None;
            }
            _ => {}
        }
    }
}

/// The folder `OpenCode` loads: whether this binary wrote it, and whether the
/// skills and the scripts its hooks run are there.
fn inspect_bundle(client: &mut Client, environment: &Environment) {
    let root = &environment.bundle;
    let (state, message) = match bundle::condition(Kind::Opencode, root) {
        Condition::Current => (
            State::Present,
            "OpenCode's config lists Mash's package, and the folder of skills and scripts it runs matches this CLI.",
        ),
        Condition::Stale => (
            State::Outdated,
            "Mash's plugin folder was written by a Mash with a different plugin.",
        ),
        Condition::Incomplete => (
            State::Missing,
            "Mash's plugin folder has lost files since `mash init` wrote it.",
        ),
        Condition::Missing => (
            State::Missing,
            "OpenCode's config lists Mash's package, but the folder Mash writes for it is gone.",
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
    plugin::hook_dependencies(client, root, environment, &root.join("hooks"));
    // The package's hooks, and the script each runs.
    for (event, script) in [
        ("session prompt (first)", "session_start.py"),
        ("session prompt", "prompt_recall.py"),
        ("tool execute.after", "file_context.py"),
    ] {
        let path = root.join("hooks").join(script);
        if plugin::readable_file(&path) {
            client.add(
                Component::Hooks,
                State::Present,
                Some(&path),
                &format!("{event} script found; hook execution has not been tested."),
                None,
            );
        } else {
            client.add(
                Component::Hooks,
                State::Missing,
                Some(&path),
                &format!("{event} script is missing."),
                Some(REPAIR),
            );
        }
    }
}

/// `OpenCode`'s config file, which its own CLI edits, and the folder
/// `mash init` writes.
pub(super) fn edited_files(environment: &Environment) -> Vec<PathBuf> {
    vec![global(environment).path, environment.bundle.clone()]
}

/// Whether the global config holds a Mash MCP registration and lists Mash's
/// package.
pub(super) fn connection(environment: &Environment) -> (bool, bool) {
    let global = global(environment);
    (global.server.is_some(), global.listed)
}

/// The user-level Mash MCP registration.
pub(super) fn server(environment: &Environment) -> Option<Server> {
    global(environment)
        .server
        .map(|(server, _)| server.into_server())
}

#[cfg(test)]
mod tests;
