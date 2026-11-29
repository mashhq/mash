//! GitHub Copilot CLI: `~/.copilot` (`mcp-config.json`, the comment-headed
//! `config.json`) and the installed plugin copy with `hooks/copilot.json`.
use super::clients::{Server, inspect_server, project_override, settings};
use super::{Client, Component, Environment, State, plugin, read, read_bytes};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Copilot's `mcp-config.json`, and a workspace `.mcp.json` or `.github/mcp.json`.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CopilotMcp {
    #[serde(default)]
    mcp_servers: BTreeMap<String, Server>,
}

/// The one key Mash reads from Copilot's `config.json`, which also holds
/// sign-in tokens under other keys.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Copilot {
    #[serde(default)]
    installed_plugins: Vec<CopilotPlugin>,
}

#[derive(Deserialize)]
struct CopilotPlugin {
    name: Option<String>,
    /// The installed copy, or the source directory of a local marketplace.
    cache_path: Option<PathBuf>,
    enabled: Option<bool>,
}

impl Copilot {
    fn mash(&self) -> Vec<&CopilotPlugin> {
        self.installed_plugins
            .iter()
            .filter(|plugin| plugin.name.as_deref() == Some("mash"))
            .collect()
    }
}

pub(super) fn inspect(client: &mut Client, environment: &Environment) {
    let path = environment.copilot.join("config.json");
    let config: Copilot = match read_commented_json(&path) {
        Ok(config) => config.unwrap_or_default(),
        Err(message) => {
            client.add(
                Component::Configuration,
                State::Invalid,
                Some(&path),
                message,
                Some("Repair the agent settings file, then rerun mash status --installation."),
            );
            Copilot::default()
        }
    };
    let mcp_path = environment.copilot.join("mcp-config.json");
    let mcp: CopilotMcp = settings(client, &mcp_path);
    let plugins = config.mash();
    // An installed plugin without the flag counts as enabled: only an
    // explicit `false` is known to switch it off.
    client.expected |= mcp.mcp_servers.contains_key("mash")
        || plugins.iter().any(|plugin| plugin.enabled != Some(false));
    match plugins.as_slice() {
        [] => plugin::missing(client, &path),
        [installed] if installed.enabled == Some(false) => client.add(
            Component::Plugin,
            State::Disabled,
            Some(&path),
            "Mash plugin is disabled.",
            Some("Enable the Mash plugin with Copilot's `copilot plugin enable` command."),
        ),
        [installed] => match &installed.cache_path {
            Some(root) => {
                plugin::inspect(client, &environment.copilot.join(root), environment, None);
            }
            None => client.add(
                Component::Plugin,
                State::Invalid,
                Some(&path),
                "The installed Mash plugin names no directory.",
                Some("Reinstall the Mash plugin through the client."),
            ),
        },
        _ => client.add(
            Component::Plugin,
            State::Unverified,
            Some(&path),
            "Multiple Mash plugin installations are registered.",
            Some("Inspect the active Mash copy with `copilot plugin list`."),
        ),
    }
    inspect_server(client, mcp.mcp_servers.get("mash"), &mcp_path, environment);
    for relative in [".mcp.json", ".github/mcp.json"] {
        let path = environment.cwd.join(relative);
        match read::<CopilotMcp>(&path) {
            Ok(Some(workspace)) if workspace.mcp_servers.contains_key("mash") => {
                project_override(client, &path);
            }
            Err(message) => {
                client.add(
                    Component::Configuration,
                    State::Unverified,
                    Some(&path),
                    message,
                    Some("Check the workspace MCP settings in Copilot."),
                );
                client.launch = None;
            }
            _ => {}
        }
    }
}

/// The files Copilot's own CLI edits when `mash init` registers Mash.
pub(super) fn edited_files(environment: &Environment) -> Vec<PathBuf> {
    vec![
        environment.copilot.join("mcp-config.json"),
        environment.copilot.join("config.json"),
        environment.copilot.join("installed-plugins"),
    ]
}

/// Whether user settings hold a Mash MCP registration and a Mash plugin.
pub(super) fn connection(environment: &Environment) -> (bool, bool) {
    let config = read_commented_json::<Copilot>(&environment.copilot.join("config.json"))
        .ok()
        .flatten()
        .unwrap_or_default();
    (server(environment).is_some(), !config.mash().is_empty())
}

/// The user-level Mash MCP registration.
pub(super) fn server(environment: &Environment) -> Option<Server> {
    read::<CopilotMcp>(&environment.copilot.join("mcp-config.json"))
        .ok()
        .flatten()
        .and_then(|config| config.mcp_servers.get("mash").cloned())
}

/// Copilot's `config.json` is a JSON object after leading `//` comment lines.
/// It also holds sign-in tokens: only the typed fields are kept, and a
/// failure reports nothing from the file.
fn read_commented_json<T: serde::de::DeserializeOwned>(
    path: &Path,
) -> Result<Option<T>, &'static str> {
    let Some(bytes) = read_bytes(path)? else {
        return Ok(None);
    };
    let mut text = std::str::from_utf8(&bytes).map_err(|_| "Settings file is not UTF-8.")?;
    loop {
        text = text.trim_start();
        if !text.starts_with("//") {
            break;
        }
        text = text.split_once('\n').map_or("", |(_, rest)| rest);
    }
    serde_json::from_str(text)
        .map(Some)
        .map_err(|_| "Invalid or unsupported JSON settings; inspect the file in the agent client.")
}

#[derive(Deserialize)]
struct CopilotHookFile {
    hooks: BTreeMap<String, Vec<CopilotHook>>,
}

#[derive(Deserialize)]
struct CopilotHook {
    #[serde(rename = "type")]
    kind: String,
    bash: Option<String>,
}

/// Copilot loads `hooks/copilot.json`, in its own format: camelCase events,
/// each a flat list of commands. Only the `bash` command is compared; the
/// `powershell` one is untested on Windows.
pub(super) fn hooks(client: &mut Client, root: &Path, environment: &Environment) {
    let path = root.join("hooks/copilot.json");
    plugin::hook_dependencies(client, root, environment, &path);
    let definition = match read::<CopilotHookFile>(&path) {
        Ok(Some(definition)) => definition,
        Ok(None) => {
            client.add(
                Component::Hooks,
                State::Missing,
                Some(&path),
                "Bundled hook definitions are missing.",
                Some("Reinstall the Mash plugin."),
            );
            return;
        }
        Err(message) => {
            client.add(
                Component::Hooks,
                State::Invalid,
                Some(&path),
                message,
                Some("Reinstall the Mash plugin."),
            );
            return;
        }
    };
    for (event, script) in [
        ("sessionStart", "session_start.py"),
        ("userPromptSubmitted", "prompt_recall.py"),
        ("postToolUse", "file_context.py"),
    ] {
        let expected_command = format!(
            "sh \"${{COPILOT_PLUGIN_ROOT}}/hooks/python.sh\" \"${{COPILOT_PLUGIN_ROOT}}/hooks/{script}\" 2>/dev/null || true"
        );
        let matched = definition
            .hooks
            .get(event)
            .into_iter()
            .flatten()
            .any(|hook| hook.kind == "command" && hook.bash.as_deref() == Some(&expected_command));
        let script_path = root.join("hooks").join(script);
        if matched && plugin::readable_file(&script_path) {
            client.add(
                Component::Hooks,
                State::Present,
                Some(&script_path),
                &format!("{event} command and script found; hook execution has not been tested."),
                None,
            );
        } else {
            client.add(
                Component::Hooks,
                State::Missing,
                Some(&path),
                &format!("{event} bundled command or script is missing or modified."),
                Some("Refresh the bundled Mash hooks; inspect intentional custom commands in the client."),
            );
        }
    }
}
