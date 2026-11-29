//! The agent CLIs Mash can register itself with, and the commands that do it.
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
#[schemars(rename = "SetupAgent")]
pub enum Agent {
    Codex,
    ClaudeCode,
    // GitHub Copilot CLI. A doc comment here would turn the generated
    // schema's flat enum into a `oneOf`.
    Copilot,
    // OpenCode, spelled as the history provider is.
    Opencode,
    // Google Antigravity, through its `agy` CLI; spelled as the history
    // provider is.
    Antigravity,
    // Cursor, spelled as the history provider is. Its CLI registers no MCP
    // server and installs no plugin, so `mash init` writes Mash's own
    // entries into Cursor's user files: the one agent it does that for.
    Cursor,
}

/// How Mash's plugin (skills and session hooks) reaches an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginSource {
    /// The agent's own marketplace: the online commands that install and
    /// enable mash@mash.
    Marketplace(&'static str),
    /// The agent has no marketplace Mash is in. `mash init` writes the
    /// plugin into Mash's own folder and registers that folder through the
    /// agent's CLI, offline. For Cursor, whose CLI has no command for it,
    /// Mash copies the folder into Cursor's local plugins itself.
    Bundled,
}

/// How one thing `mash init` added to an agent is taken out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AgentRemoval")]
pub enum Removal {
    /// The agent CLI command that removes it.
    Command(&'static str),
    /// The agent's CLI has no command for it: the entry to delete from the
    /// agent's own settings, which Mash never edits.
    ByHand(&'static str),
    /// Cursor only: Mash wrote this entry into the agent's own files, so
    /// `mash uninstall` deletes it. The text says what that is, for doing
    /// it by hand.
    ByMash(&'static str),
}

impl Removal {
    /// The command, or the instruction for doing it by hand.
    pub const fn text(self) -> &'static str {
        match self {
            Self::Command(text) | Self::ByHand(text) | Self::ByMash(text) => text,
        }
    }
}

impl Agent {
    /// Every agent `mash init` can connect, in the order it offers them.
    pub const ALL: [Self; 6] = [
        Self::ClaudeCode,
        Self::Codex,
        Self::Copilot,
        Self::Opencode,
        Self::Antigravity,
        Self::Cursor,
    ];

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
            Self::Copilot => "GitHub Copilot",
            Self::Opencode => "OpenCode",
            Self::Antigravity => "Antigravity",
            Self::Cursor => "Cursor",
        }
    }

    /// The `--agent` value and JSON name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude-code",
            Self::Copilot => "copilot",
            Self::Opencode => "opencode",
            Self::Antigravity => "antigravity",
            Self::Cursor => "cursor",
        }
    }

    /// The agent's own command-line program.
    pub const fn program(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude",
            Self::Copilot => "copilot",
            Self::Opencode => "opencode",
            // The Antigravity CLI. The app and the IDE are separate
            // products that may be installed without it.
            Self::Antigravity => "agy",
            // The Cursor CLI. The same program may also be installed as
            // `agent`, too generic a name to take for Cursor's.
            Self::Cursor => "cursor-agent",
        }
    }

    /// Whether `mash init` connects the agent through its CLI, and so
    /// cannot without it. Cursor's has no command for either step: Mash
    /// writes its own entries into Cursor's files, and the CLI only
    /// approves the server.
    pub const fn connects_through_cli(self) -> bool {
        !matches!(self, Self::Cursor)
    }

    /// How Mash's user-level MCP registration is removed.
    pub const fn remove_mcp(self) -> Removal {
        match self {
            Self::Codex => Removal::Command("codex mcp remove mash"),
            Self::ClaudeCode => Removal::Command("claude mcp remove --scope user mash"),
            // Copilot's `mcp` commands edit user settings only; they take no scope.
            Self::Copilot => Removal::Command("copilot mcp remove mash"),
            // OpenCode can add a server but has no command that removes one.
            Self::Opencode => Removal::ByHand(
                "Delete the \"mash\" entry under \"mcp\" (in OpenCode 2, under \"servers\" there) in OpenCode's global config (~/.config/opencode/opencode.json or opencode.jsonc)",
            ),
            Self::Antigravity => Removal::Command("agy mcp remove mash"),
            Self::Cursor => Removal::ByMash(
                "Delete the \"mash\" entry under \"mcpServers\" in ~/.cursor/mcp.json",
            ),
        }
    }

    /// What registers `executable` as Mash's MCP server: the agent CLI's
    /// command or, for Cursor, which has none, the entry to write.
    pub fn add_mcp(self, executable: &str) -> String {
        match self {
            Self::Codex => format!("codex mcp add mash -- {executable} mcp"),
            Self::ClaudeCode => format!("claude mcp add --scope user mash -- {executable} mcp"),
            Self::Copilot => format!("copilot mcp add mash -- {executable} mcp"),
            // Adding again replaces the entry.
            Self::Opencode => format!("opencode mcp add mash -- {executable} mcp"),
            // "Add or update": adding again replaces the entry here too.
            Self::Antigravity => format!("agy mcp add mash -- {executable} mcp"),
            Self::Cursor => format!(
                "\"mash\": {{\"type\": \"stdio\", \"command\": \"{executable}\", \"args\": [\"mcp\"]}} under \"mcpServers\" in ~/.cursor/mcp.json"
            ),
        }
    }

    /// Where the agent gets the Mash plugin from.
    pub const fn install_plugin(self) -> PluginSource {
        match self {
            Self::ClaudeCode => PluginSource::Marketplace(
                "claude plugin marketplace add mashhq/mash && claude plugin install mash@mash",
            ),
            Self::Codex => PluginSource::Marketplace(
                "codex plugin marketplace add mashhq/mash && codex plugin add mash@mash",
            ),
            Self::Copilot => PluginSource::Marketplace(
                "copilot plugin marketplace add mashhq/mash && copilot plugin install mash@mash",
            ),
            Self::Opencode | Self::Antigravity | Self::Cursor => PluginSource::Bundled,
        }
    }

    /// How the Mash plugin is removed.
    pub const fn remove_plugin(self) -> Removal {
        match self {
            Self::Codex => Removal::Command("codex plugin remove mash@mash"),
            Self::ClaudeCode => Removal::Command("claude plugin uninstall mash@mash"),
            Self::Copilot => Removal::Command("copilot plugin uninstall mash@mash"),
            // OpenCode 1 can add a plugin but has no command that removes
            // one; OpenCode 2 has, for the package it installed.
            Self::Opencode => Removal::ByHand(
                "Delete the line naming ~/.mash/plugin/opencode under \"plugin\" in OpenCode's global config (~/.config/opencode/opencode.json or opencode.jsonc); in OpenCode 2, run `opencode plugin list` and `opencode plugin remove` with the mash package it names",
            ),
            Self::Antigravity => Removal::Command("agy plugin uninstall mash"),
            Self::Cursor => Removal::ByMash("Delete the folder ~/.cursor/plugins/local/mash"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Agent, PluginSource, Removal};

    #[test]
    fn agent_copilot_commands_are_user_level_and_leave_the_others_unchanged() {
        let agent = Agent::Copilot;
        assert_eq!(agent.as_str(), "copilot");
        assert_eq!(agent.program(), "copilot");
        assert_eq!(serde_json::to_string(&agent).unwrap(), "\"copilot\"");
        assert_eq!(
            agent.add_mcp("/bin/mash"),
            "copilot mcp add mash -- /bin/mash mcp"
        );
        assert_eq!(
            agent.remove_mcp(),
            Removal::Command("copilot mcp remove mash")
        );
        assert_eq!(
            agent.install_plugin(),
            PluginSource::Marketplace(
                "copilot plugin marketplace add mashhq/mash && copilot plugin install mash@mash"
            )
        );
        assert_eq!(
            agent.remove_plugin().text(),
            "copilot plugin uninstall mash@mash"
        );
        assert_eq!(
            Agent::ClaudeCode.remove_mcp().text(),
            "claude mcp remove --scope user mash"
        );
        assert_eq!(
            Agent::Codex.remove_plugin().text(),
            "codex plugin remove mash@mash"
        );
    }

    #[test]
    fn agent_opencode_is_named_like_its_history_and_removed_by_hand() {
        let agent = Agent::Opencode;
        assert_eq!(agent.as_str(), "opencode");
        assert_eq!(agent.program(), "opencode");
        assert_eq!(serde_json::to_string(&agent).unwrap(), "\"opencode\"");
        assert_eq!(
            <Agent as clap::ValueEnum>::from_str("opencode", false),
            Ok(agent)
        );
        assert_eq!(
            agent.add_mcp("/bin/mash"),
            "opencode mcp add mash -- /bin/mash mcp"
        );
        // Mash writes the plugin itself; nothing is fetched from a marketplace.
        assert_eq!(agent.install_plugin(), PluginSource::Bundled);
        // OpenCode has no remove commands, so neither is offered as one.
        assert!(matches!(agent.remove_mcp(), Removal::ByHand(_)));
        assert!(matches!(agent.remove_plugin(), Removal::ByHand(_)));
    }

    #[test]
    fn agent_antigravity_runs_agy_and_is_removed_by_its_commands() {
        let agent = Agent::Antigravity;
        assert_eq!(agent.as_str(), "antigravity");
        assert_eq!(agent.display_name(), "Antigravity");
        assert_eq!(agent.program(), "agy");
        assert_eq!(serde_json::to_string(&agent).unwrap(), "\"antigravity\"");
        assert_eq!(
            <Agent as clap::ValueEnum>::from_str("antigravity", false),
            Ok(agent)
        );
        assert_eq!(
            agent.add_mcp("/bin/mash"),
            "agy mcp add mash -- /bin/mash mcp"
        );
        // Mash writes the plugin itself and `agy plugin install` copies it.
        assert_eq!(agent.install_plugin(), PluginSource::Bundled);
        assert_eq!(agent.remove_mcp(), Removal::Command("agy mcp remove mash"));
        assert_eq!(
            agent.remove_plugin(),
            Removal::Command("agy plugin uninstall mash")
        );
    }

    #[test]
    fn agent_cursor_needs_no_cli_and_names_the_entries_mash_writes() {
        let agent = Agent::Cursor;
        assert_eq!(agent.as_str(), "cursor");
        assert_eq!(agent.display_name(), "Cursor");
        assert_eq!(agent.program(), "cursor-agent");
        assert_eq!(serde_json::to_string(&agent).unwrap(), "\"cursor\"");
        assert_eq!(
            <Agent as clap::ValueEnum>::from_str("cursor", false),
            Ok(agent)
        );
        // The only agent Mash connects by writing its files.
        assert!(!agent.connects_through_cli());
        assert!(
            Agent::ALL
                .iter()
                .all(|other| *other == agent || other.connects_through_cli())
        );
        assert_eq!(agent.install_plugin(), PluginSource::Bundled);
        // There is no command to offer: the text names the entry.
        let entry = agent.add_mcp("/bin/mash");
        assert!(entry.contains("\"command\": \"/bin/mash\""), "{entry}");
        assert!(entry.contains("~/.cursor/mcp.json"), "{entry}");
        assert!(matches!(agent.remove_mcp(), Removal::ByMash(_)));
        assert!(matches!(agent.remove_plugin(), Removal::ByMash(_)));
        assert_eq!(Agent::ALL.last(), Some(&agent));
    }
}
