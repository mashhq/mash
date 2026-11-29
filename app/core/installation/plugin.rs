use super::{Agent, Client, Component, Environment, State, clients::Hooks, executable, read};
use crate::config::PluginSource;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

mod versions;
#[cfg(all(test, unix))]
pub(super) use versions::expected_stamp;

pub(super) fn missing(client: &mut Client, path: &Path) {
    client.add(
        Component::Plugin,
        State::Missing,
        Some(path),
        "Mash history plugin registration or installed files are missing.",
        Some(&remedy(client.agent)),
    );
}

/// What the plugin adds, and what installs it.
pub(super) fn remedy(agent: Agent) -> String {
    match agent.install_plugin() {
        PluginSource::Marketplace(commands) => format!(
            "The Mash MCP tools work without the plugin; the mash@mash plugin adds the history skill and session hooks. When online, run `{commands}`, then restart the agent."
        ),
        PluginSource::Bundled => "The Mash MCP tools work without the plugin; it adds the Mash skills and session recall. Run `mash init`, then restart the agent.".to_owned(),
    }
}

pub(super) fn cached_roots(client: &mut Client, path: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(path) {
        Ok(entries) => {
            let mut roots = vec![];
            for entry in entries {
                match entry {
                    Ok(entry) if entry.path().is_dir() => roots.push(entry.path()),
                    Ok(_) => {}
                    Err(_) => client.add(
                        Component::Plugin,
                        State::Unverified,
                        Some(path),
                        "Cannot enumerate every cached plugin version.",
                        Some("Check plugin cache permissions."),
                    ),
                }
            }
            roots
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(_) => {
            client.add(
                Component::Plugin,
                State::Unverified,
                Some(path),
                "Cannot read the plugin cache.",
                Some("Check plugin cache permissions."),
            );
            vec![]
        }
    }
}

#[derive(Deserialize)]
struct Installed {
    plugins: BTreeMap<String, Vec<Install>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Install {
    scope: String,
    install_path: PathBuf,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Marketplace {
    source: MarketplaceSource,
    install_location: PathBuf,
}

#[derive(Deserialize)]
struct MarketplaceSource {
    source: String,
}

#[derive(Deserialize)]
struct Catalog {
    plugins: Vec<CatalogPlugin>,
}

#[derive(Deserialize)]
struct CatalogPlugin {
    name: String,
    source: CatalogSource,
}

/// A catalog entry names a path inside its marketplace or a remote source.
#[derive(Deserialize)]
#[serde(untagged)]
enum CatalogSource {
    Path(String),
    Remote(serde::de::IgnoredAny),
}

/// Claude Code reads a plugin from a directory marketplace in place. Its
/// registry's `installPath` then still names the cache copy made when the
/// plugin was first installed, which no session loads.
fn claude_directory_root(id: &str, environment: &Environment) -> Option<PathBuf> {
    let (plugin, marketplace) = id.split_once('@')?;
    let known = environment.claude.join("plugins/known_marketplaces.json");
    let mut known = read::<BTreeMap<String, Marketplace>>(&known).ok()??;
    let entry = known.remove(marketplace)?;
    if entry.source.source != "directory" {
        return None;
    }
    let catalog = entry
        .install_location
        .join(".claude-plugin/marketplace.json");
    let listed = read::<Catalog>(&catalog)
        .ok()??
        .plugins
        .into_iter()
        .find(|listed| listed.name == plugin)?;
    let CatalogSource::Path(source) = listed.source else {
        return None;
    };
    let mut root = entry.install_location;
    for part in Path::new(&source).components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::Normal(name) => root.push(name),
            _ => return None,
        }
    }
    Some(root)
}

/// Whether Claude Code's plugin registry lists a Mash plugin installation.
pub(super) fn claude_installed(environment: &Environment) -> bool {
    read::<Installed>(&environment.claude.join("plugins/installed_plugins.json"))
        .ok()
        .flatten()
        .is_some_and(|installed| {
            installed
                .plugins
                .iter()
                .any(|(id, installs)| id.starts_with("mash@") && !installs.is_empty())
        })
}

pub(super) fn claude_install(client: &mut Client, id: &str, environment: &Environment) {
    let path = environment.claude.join("plugins/installed_plugins.json");
    match read::<Installed>(&path) {
        Ok(Some(installed)) => {
            let installs: Vec<_> = installed
                .plugins
                .get(id)
                .into_iter()
                .flatten()
                .filter(|install| install.scope == "user")
                .collect();
            match installs.as_slice() {
                [install] => {
                    let root = claude_directory_root(id, environment)
                        .unwrap_or_else(|| install.install_path.clone());
                    inspect(client, &root, environment, None);
                }
                [] => missing(client, &path),
                _ => client.add(
                    Component::Plugin,
                    State::Unverified,
                    Some(&path),
                    "Multiple user installations are registered.",
                    Some("Inspect the active Mash copy in Claude Code's plugin settings."),
                ),
            }
        }
        Ok(None) => missing(client, &path),
        Err(message) => client.add(
            Component::Plugin,
            State::Invalid,
            Some(&path),
            message,
            Some("Repair or reinstall the Mash plugin with Claude Code."),
        ),
    }
}

#[derive(Deserialize)]
struct Manifest {
    name: String,
    version: String,
    hooks: Option<String>,
    skills: Option<String>,
}

#[derive(Deserialize)]
struct HookFile {
    hooks: BTreeMap<String, Vec<Group>>,
}

#[derive(Deserialize)]
struct Group {
    hooks: Vec<Hook>,
}

#[derive(Deserialize)]
struct Hook {
    #[serde(rename = "type")]
    kind: String,
    command: Option<String>,
}

pub(super) fn inspect(
    client: &mut Client,
    root: &Path,
    environment: &Environment,
    trust: Option<(&str, &Hooks)>,
) {
    let (manifest, hook_file) = match client.agent {
        Agent::Codex => (".codex-plugin/plugin.json", "hooks/hooks.json"),
        Agent::ClaudeCode => (".claude-plugin/plugin.json", "hooks/hooks.json"),
        Agent::Copilot => (".github/plugin/plugin.json", "hooks/copilot.json"),
        // Mash writes these plugins itself; `opencode.rs`,
        // `antigravity.rs` and `cursor.rs` inspect them.
        Agent::Opencode | Agent::Antigravity | Agent::Cursor => return,
    };
    let path = root.join(manifest);
    let expected = versions::expected_stamp();
    let version = match read::<Manifest>(&path) {
        Ok(Some(manifest)) if manifest.name == "mash" => {
            if manifest
                .hooks
                .as_deref()
                .is_some_and(|path| path.strip_prefix("./").unwrap_or(path) != hook_file)
                || manifest
                    .skills
                    .as_deref()
                    .is_some_and(|path| path != "./skills/" && path != "skills/")
            {
                client.add(Component::Plugin, State::Unverified, Some(&path), "Manifest overrides the bundled hook or skill paths; effective resources are unverified.", Some("Restore the bundled Mash manifest or inspect the custom paths in the client."));
            }
            versions::inspect_manifest(client, &path, manifest.version, &expected.plugin_version)
        }
        Ok(None) => {
            missing(client, &path);
            None
        }
        Ok(Some(_)) => {
            client.add(
                Component::Plugin,
                State::Invalid,
                Some(&path),
                "Manifest does not identify the Mash plugin.",
                Some("Reinstall Mash from its marketplace."),
            );
            None
        }
        Err(message) => {
            client.add(
                Component::Plugin,
                State::Invalid,
                Some(&path),
                message,
                Some("Reinstall the Mash plugin."),
            );
            None
        }
    };
    let skill = root.join("skills/mash-history/SKILL.md");
    let readable = readable_file(&skill);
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
        (!readable).then_some("Refresh or reinstall the Mash history plugin."),
    );
    versions::inspect_stamp(
        client,
        &root.join("skills/mash-history/contract.json"),
        version.as_ref(),
        &expected,
    );
    if client.agent == Agent::Copilot {
        super::copilot::hooks(client, root, environment);
    } else {
        hooks(client, root, environment, trust);
    }
}

fn hooks(
    client: &mut Client,
    root: &Path,
    environment: &Environment,
    trust: Option<(&str, &Hooks)>,
) {
    let path = root.join("hooks/hooks.json");
    hook_dependencies(client, root, environment, &path);
    let definition = match read::<HookFile>(&path) {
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
    for (event, key, script) in [
        ("SessionStart", "session_start", "session_start.py"),
        ("UserPromptSubmit", "user_prompt_submit", "prompt_recall.py"),
        ("PreToolUse", "pre_tool_use", "file_context.py"),
    ] {
        let entries: Vec<_> = definition
            .hooks
            .get(event)
            .into_iter()
            .flatten()
            .enumerate()
            .flat_map(|(group, value)| {
                value
                    .hooks
                    .iter()
                    .enumerate()
                    .map(move |(index, hook)| (group, index, hook))
            })
            .collect();
        let expected_command = format!(
            "sh \"${{CLAUDE_PLUGIN_ROOT}}/hooks/python.sh\" \"${{CLAUDE_PLUGIN_ROOT}}/hooks/{script}\" 2>/dev/null || true"
        );
        let matched = entries.iter().find(|(_, _, hook)| {
            hook.kind == "command" && hook.command.as_deref() == Some(&expected_command)
        });
        let script_path = root.join("hooks").join(script);
        if matched.is_none() || !readable_file(&script_path) {
            client.add(Component::Hooks, State::Missing, Some(&path), &format!("{event} bundled command or script is missing or modified."), Some("Refresh the bundled Mash hooks; inspect intentional custom commands in the client."));
            continue;
        }
        client.add(
            Component::Hooks,
            State::Present,
            Some(&script_path),
            &format!("{event} command and script found; hook execution has not been tested."),
            None,
        );
        if let (Some((id, settings)), Some((group, index, _))) = (trust, matched) {
            let state_key = format!("{id}:hooks/hooks.json:{key}:{group}:{index}");
            let state = settings.state.get(&state_key);
            let (status, message) = if state.is_some_and(|state| state.enabled == Some(false)) {
                (
                    State::Disabled,
                    "Hook is explicitly disabled in Codex user settings.",
                )
            } else if state
                .is_none_or(|state| state.trusted_hash.as_deref().is_none_or(str::is_empty))
            {
                (
                    State::Missing,
                    "No user-level Codex trust record found for this hook.",
                )
            } else {
                (
                    State::Unverified,
                    "Codex hook trust record exists; only Codex can verify its hash against the effective hook definition.",
                )
            };
            client.add(Component::HookTrust, status, Some(&environment.codex.join("config.toml")), message, Some("Open /hooks in Codex, review and trust the current Mash hooks, then start a new session."));
        }
    }
}

pub(super) fn hook_dependencies(
    client: &mut Client,
    root: &Path,
    environment: &Environment,
    definition: &Path,
) {
    for helper in ["recall_common.py", "record_recall.py", "python.sh"] {
        let helper = root.join("hooks").join(helper);
        if !readable_file(&helper) {
            client.add(
                Component::Hooks,
                State::Missing,
                Some(&helper),
                "Required recall helper is missing or unreadable.",
                Some("Reinstall the Mash plugin."),
            );
        }
    }
    // hooks/python.sh runs the first of these that works.
    if ["python3", "python", "py"]
        .iter()
        .all(|name| executable(name, environment).is_none())
    {
        client.add(
            Component::Hooks,
            State::Missing,
            Some(definition),
            "No Python 3 (python3, python or py) required by the bundled hooks is executable on this CLI's PATH.",
            Some("Install Python 3.9 or later and make it available to the agent's hook environment."),
        );
    }
}

pub(super) fn readable_file(path: &Path) -> bool {
    std::fs::File::open(path).is_ok_and(|file| {
        file.metadata()
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
    })
}
