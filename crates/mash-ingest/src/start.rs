//! How a Claude Code or Codex chat began, from the session's own records.
//!
//! Codex names it on the rollout's first `session_meta` (`source`), Claude
//! Code on every record (`entrypoint`). Claude Code's `sdk-cli` front end runs
//! both scripts (`claude -p`, Agent SDK programs) and chat apps a person types
//! into (the desktop and phone apps), so for Claude Code the first prompt's
//! own origin decides when it is recorded: a person's prompt opens an
//! interactive chat, a prompt sent by a program, a schedule or another agent
//! opens a headless one. A subagent's chat is always headless: its parent
//! started it. Names this build does not know keep their text with an
//! unknown mode.
use crate::json::{Kind, Record, origin::TurnOrigin};
use crate::provider::Provider;
use mash_model::chat_start::{ChatStart, StartMode};

/// Codex's `session_meta.source` names.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CodexStart {
    /// The terminal UI.
    Cli,
    /// The desktop and editor apps and the phone's remote sessions.
    Vscode,
    /// `codex exec`.
    Exec,
    /// `codex mcp-server`, driven by another agent.
    Mcp,
    /// A thread another Codex thread spawned.
    Subagent,
    Unknown(String),
}

impl CodexStart {
    pub fn parse(name: &str) -> Self {
        match name {
            "cli" => Self::Cli,
            "vscode" => Self::Vscode,
            "exec" => Self::Exec,
            "mcp" => Self::Mcp,
            "subagent" => Self::Subagent,
            other => Self::Unknown(other.to_owned()),
        }
    }

    /// The start a rollout or thread store records with this `source`.
    pub fn of(source: &crate::subagent::CodexSource) -> Option<Self> {
        match source {
            crate::subagent::CodexSource::Subagent { .. } => Some(Self::Subagent),
            crate::subagent::CodexSource::Named(name) => Some(Self::parse(name)),
            crate::subagent::CodexSource::Other(_) => None,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Cli => "cli",
            Self::Vscode => "vscode",
            Self::Exec => "exec",
            Self::Mcp => "mcp",
            Self::Subagent => "subagent",
            Self::Unknown(name) => name,
        }
    }

    pub fn start(&self) -> ChatStart {
        let mode = match self {
            Self::Cli | Self::Vscode => StartMode::Interactive,
            Self::Exec | Self::Mcp | Self::Subagent => StartMode::Headless,
            Self::Unknown(_) => StartMode::Unknown,
        };
        ChatStart::new(mode, Some(self.name()))
    }
}

/// Claude Code's `entrypoint` names.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ClaudeEntrypoint {
    /// The terminal UI.
    Cli,
    /// The Claude desktop app.
    Desktop,
    /// The editor extension.
    Vscode,
    /// `claude -p`, the Agent SDK and apps built on it, people's chat apps
    /// among them.
    Sdk(String),
    Unknown(String),
}

impl ClaudeEntrypoint {
    pub fn parse(name: &str) -> Self {
        match name {
            "cli" => Self::Cli,
            "claude-desktop" => Self::Desktop,
            "claude-vscode" => Self::Vscode,
            sdk if sdk.starts_with("sdk-") => Self::Sdk(sdk.to_owned()),
            other => Self::Unknown(other.to_owned()),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Cli => "cli",
            Self::Desktop => "claude-desktop",
            Self::Vscode => "claude-vscode",
            Self::Sdk(name) | Self::Unknown(name) => name,
        }
    }

    /// The mode the front end alone shows, without the first prompt's origin.
    fn mode(&self) -> StartMode {
        match self {
            Self::Cli | Self::Desktop | Self::Vscode => StartMode::Interactive,
            Self::Sdk(_) | Self::Unknown(_) => StartMode::Unknown,
        }
    }
}

/// Reads a chat's start from its records as the parser passes them.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observer {
    codex: Option<CodexStart>,
    entrypoint: Option<ClaudeEntrypoint>,
    /// Whether the first prompt was seen, and the mode its recorded origin
    /// shows, if any.
    prompted: bool,
    first_prompt: Option<StartMode>,
}

impl Observer {
    /// Codex: the rollout's own first `session_meta`, which the caller selects.
    pub fn codex(&mut self, source: Option<&crate::subagent::CodexSource>) {
        if self.codex.is_none() {
            self.codex = source.and_then(CodexStart::of);
        }
    }

    pub fn observe(&mut self, provider: Provider, record: &Record) {
        if provider != Provider::ClaudeCode {
            return;
        }
        if self.entrypoint.is_none() {
            self.entrypoint = record.entrypoint.as_deref().map(ClaudeEntrypoint::parse);
        }
        if !self.prompted && record.kind == Kind::User && !record.injected() {
            self.prompted = true;
            self.first_prompt = prompt_mode(record);
        }
    }

    pub fn finish(self, provider: Provider, subagent: bool) -> ChatStart {
        let mut start = match provider {
            Provider::Codex => self.codex.map_or_default(|codex| codex.start()),
            Provider::ClaudeCode => self.entrypoint.map_or_else(ChatStart::default, |entry| {
                let mode = self.first_prompt.unwrap_or_else(|| entry.mode());
                ChatStart::new(mode, Some(entry.name()))
            }),
            _ => ChatStart::default(),
        };
        if subagent {
            start.mode = StartMode::Headless;
        }
        start
    }
}

/// What a Claude Code prompt's own fields say about who started its turn.
fn prompt_mode(record: &Record) -> Option<StartMode> {
    if record.says_person() {
        return Some(StartMode::Interactive);
    }
    match record.turn_origin? {
        TurnOrigin::Human => Some(StartMode::Interactive),
        TurnOrigin::Sdk
        | TurnOrigin::Scheduled
        | TurnOrigin::Peer
        | TurnOrigin::TaskNotification => Some(StartMode::Headless),
        TurnOrigin::HostSynthetic | TurnOrigin::System | TurnOrigin::Other => None,
    }
}

#[cfg(test)]
mod tests;
