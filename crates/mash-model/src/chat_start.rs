//! How a chat began: a person in the agent's own app, or a program or another
//! agent running the agent without one (`codex exec`, an SDK script, a
//! subagent). Adapters decide it from what the provider recorded about the
//! session, keep the provider's own name for it, and say `Unknown` when the
//! record does not tell.
//!
//! A headless start says who opened the chat, not who wrote its prompts: a
//! person can type `codex exec "..."` too. Message origin stays a separate,
//! per-message fact.
use serde::{Deserialize, Serialize};

/// The longest provider name kept for a start. Longer or unprintable names are
/// not vocabulary a provider uses; the start keeps its mode without them.
pub const MAX_VIA_CHARACTERS: usize = 64;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum StartMode {
    /// A person opened the chat in the agent's terminal, desktop, editor or
    /// phone app.
    Interactive,
    /// A program or another agent started the agent non-interactively.
    Headless,
    /// The history does not record how the chat began, or records a name this
    /// build does not know.
    #[default]
    Unknown,
}

impl StartMode {
    pub const ALL: [Self; 3] = [Self::Interactive, Self::Headless, Self::Unknown];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Interactive => "interactive",
            Self::Headless => "headless",
            Self::Unknown => "unknown",
        }
    }

    /// The stored name; anything else is not a mode this build wrote.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.as_str() == value)
    }
}

/// A chat's start as its history records it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChatStart {
    pub mode: StartMode,
    /// The provider's own name for what started the session, verbatim: Codex's
    /// `session_meta` `source` (`cli`, `vscode`, `exec`, `subagent`) or Claude
    /// Code's `entrypoint` (`cli`, `claude-desktop`, `sdk-cli`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

impl ChatStart {
    /// A start named `via` by the provider, kept when it is plausible vocabulary.
    pub fn new(mode: StartMode, via: Option<&str>) -> Self {
        Self {
            mode,
            via: via.and_then(Self::vocabulary).map(str::to_owned),
        }
    }

    fn vocabulary(name: &str) -> Option<&str> {
        let name = name.trim();
        (!name.is_empty()
            && name.chars().count() <= MAX_VIA_CHARACTERS
            && name.chars().all(|c| c.is_ascii_graphic() || c == ' '))
        .then_some(name)
    }

    /// Nothing recorded: the wire and stored rows leave it out.
    pub fn is_unknown(&self) -> bool {
        self.mode == StartMode::Unknown && self.via.is_none()
    }

    /// A valid stored or received start: the shape this build writes.
    pub fn is_valid(&self) -> bool {
        self.via
            .as_deref()
            .is_none_or(|via| Self::vocabulary(via) == Some(via))
    }
}

#[cfg(test)]
mod tests {
    use super::{ChatStart, StartMode};

    #[test]
    fn stored_names_round_trip_and_match_serde() {
        for mode in StartMode::ALL {
            assert_eq!(StartMode::parse(mode.as_str()), Some(mode));
            assert_eq!(
                serde_json::to_value(mode).unwrap(),
                serde_json::json!(mode.as_str())
            );
        }
        assert_eq!(StartMode::parse("Headless"), None);
        assert_eq!(StartMode::default(), StartMode::Unknown);
    }

    #[test]
    fn provider_names_are_kept_verbatim_only_when_they_are_vocabulary() {
        let exec = ChatStart::new(StartMode::Headless, Some("exec"));
        assert_eq!(exec.via.as_deref(), Some("exec"));
        assert!(exec.is_valid() && !exec.is_unknown());
        assert_eq!(
            serde_json::to_value(&exec).unwrap(),
            serde_json::json!({"mode": "headless", "via": "exec"})
        );
        for odd in ["", "  ", "a\nb", "é", &"x".repeat(65)] {
            let start = ChatStart::new(StartMode::Interactive, Some(odd));
            assert_eq!(start.via, None, "{odd:?}");
        }
        assert!(ChatStart::default().is_unknown());
        assert!(!ChatStart::new(StartMode::Unknown, Some("sdk-cli")).is_unknown());
        let received = ChatStart {
            mode: StartMode::Unknown,
            via: Some("a\tb".into()),
        };
        assert!(!received.is_valid());
    }
}
