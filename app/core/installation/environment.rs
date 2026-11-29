//! Where each agent keeps its user settings on this machine.
use super::Agent;
use crate::core::setup::bundle::{self, Kind};
use std::path::PathBuf;

/// The agents a report covers, in the order it lists them.
pub(super) const REPORTED: [Agent; 6] = [
    Agent::Codex,
    Agent::ClaudeCode,
    Agent::Copilot,
    Agent::Opencode,
    Agent::Antigravity,
    Agent::Cursor,
];

#[derive(Clone)]
pub(super) struct Environment {
    pub(super) home: PathBuf,
    pub(super) codex: PathBuf,
    pub(super) claude: PathBuf,
    pub(super) copilot: PathBuf,
    /// `OpenCode`'s global config directory.
    pub(super) opencode: PathBuf,
    /// The plugin folder Mash writes for `OpenCode`.
    pub(super) bundle: PathBuf,
    /// Antigravity's configuration directory, `~/.gemini/config`: the `agy`
    /// CLI keeps MCP servers, plugin switches and installed plugins there.
    pub(super) antigravity: PathBuf,
    /// The plugin folder Mash writes for `agy plugin install` to copy.
    pub(super) antigravity_bundle: PathBuf,
    /// Cursor's user directory, `~/.cursor`: `mcp.json` and the local
    /// plugins folder, the two places `mash init` writes Mash's own entries.
    pub(super) cursor: PathBuf,
    /// The plugin folder Mash writes and then copies into Cursor's.
    pub(super) cursor_bundle: PathBuf,
    pub(super) cwd: PathBuf,
    pub(super) path: std::ffi::OsString,
}

impl Environment {
    pub(super) fn discover() -> Option<Self> {
        let home = directories::BaseDirs::new()?.home_dir().to_path_buf();
        Some(Self {
            codex: std::env::var_os("CODEX_HOME")
                .map_or_else(|| home.join(".codex"), PathBuf::from),
            claude: std::env::var_os("CLAUDE_CONFIG_DIR")
                .map_or_else(|| home.join(".claude"), PathBuf::from),
            copilot: std::env::var_os("COPILOT_HOME")
                .map_or_else(|| home.join(".copilot"), PathBuf::from),
            opencode: std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .unwrap_or_else(|| home.join(".config"))
                .join("opencode"),
            bundle: bundle::directory(Kind::Opencode)
                .unwrap_or_else(|| home.join(".mash/plugin/opencode")),
            antigravity: home.join(".gemini").join("config"),
            antigravity_bundle: bundle::directory(Kind::Antigravity)
                .unwrap_or_else(|| home.join(".mash/plugin/antigravity")),
            cursor: home.join(".cursor"),
            cursor_bundle: bundle::directory(Kind::Cursor)
                .unwrap_or_else(|| home.join(".mash").join("plugin").join("cursor")),
            home,
            cwd: std::env::current_dir().ok()?,
            path: std::env::var_os("PATH").unwrap_or_default(),
        })
    }

    /// Where `agent` keeps its user settings.
    pub(super) const fn root(&self, agent: Agent) -> &PathBuf {
        match agent {
            Agent::Codex => &self.codex,
            Agent::ClaudeCode => &self.claude,
            Agent::Copilot => &self.copilot,
            Agent::Opencode => &self.opencode,
            Agent::Antigravity => &self.antigravity,
            Agent::Cursor => &self.cursor,
        }
    }
}
