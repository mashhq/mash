//! The authenticated Mashy question stream and model gateway. Every
//! language-model request goes through the service, which adds its own key.
//! A machine sends only its own credential. The gateway speaks
//! the configured upstream's own `OpenAI`-compatible dialect, so a request is
//! forwarded as the client built it, within the service's rules: the models
//! it names, the lookups listed here and no others, a reply allowance and the
//! group's monthly limits.
use crate::config::ReasoningEffort;
use serde::{Deserialize, Serialize};

pub mod caller_tools;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Speaker {
    User,
    Assistant,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub role: Speaker,
    pub content: String,
}

/// The chat the reader has on screen, so "this chat" means something.
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenChat {
    pub id: String,
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

/// A conversation so far, ending with the reader's question.
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    pub messages: Vec<Turn>,
    pub open_chat: Option<OpenChat>,
    /// Text the reader selected on screen and is asking about.
    #[serde(default)]
    pub passage: Option<String>,
    /// Minutes the reader's clock is ahead of UTC, so "yesterday" is theirs.
    #[serde(default)]
    pub utc_offset: Option<i32>,
}

/// Why an answer could not be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The model's service could not be reached or did not answer in time.
    Unreachable,
    /// The service turned the key down, or the account has no credit.
    Refused,
    /// The service is limiting requests for now.
    Limited,
    Failed,
}

/// What the calling agent can resolve to continue a handoff.
#[derive(Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GapKind {
    Clarification,
    ExternalVerification,
    HistoryCoverage,
}

#[derive(Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Gap {
    pub kind: GapKind,
    pub question: String,
    pub why: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// One step of an answer, as the browser reads it.
#[derive(Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// History is being read; no text has arrived for this step yet.
    Searching,
    Text {
        delta: String,
    },
    /// Only sent to callers that asked for a structured handoff.
    Handoff {
        gaps: Vec<Gap>,
    },
    /// A pause for the calling agent to run its own tools.
    CallerTools {
        requests: Vec<caller_tools::CallerToolRequest>,
    },
    /// The answer stream finished. A partial reply can omit requested details or a handoff.
    Done {
        partial: bool,
    },
    Failed {
        reason: Reason,
        message: String,
    },
}

/// Room for nine bounded provider turns and eight scoped reads.
pub const ANSWER_DEADLINE: std::time::Duration = std::time::Duration::from_mins(18);

/// Optional caller-owned ID for provider routing, with conversation turns still in the body.
pub const CONVERSATION_HEADER: &str = "x-mash-assistant-conversation";
pub const HANDOFF_HEADER: &str = "x-mash-assistant-handoff";

pub fn validate_conversation_id(id: &str) -> Result<(), crate::AppError> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    {
        return Err(crate::AppError::usage(
            "conversation_id must contain 1–128 ASCII letters, digits, dots, underscores or hyphens",
        ));
    }
    Ok(())
}

/// A conversation submitted by an authenticated machine, with optional local status facts.
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub ask: Ask,
    #[serde(default)]
    pub local: LocalStatus,
}

/// Separate endpoint so a service without caller tools refuses before billing.
#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToolQuestion {
    pub question: Question,
    pub caller: caller_tools::CallerTools,
}

/// Facts about the reader's machine which only the dashboard can inspect.
#[derive(Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LocalStatus {
    pub watcher_running: Option<bool>,
    pub pending_sources: Option<u64>,
    pub agents: Vec<AgentStatus>,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentStatus {
    pub agent: crate::config::Agent,
    pub connection: Connection,
    pub unverified: u64,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Connection {
    Full,
    McpOnly,
    Missing,
}

impl Ask {
    pub fn validate(&self) -> Result<(), crate::AppError> {
        if self
            .messages
            .last()
            .is_none_or(|turn| turn.role != Speaker::User || turn.content.trim().is_empty())
        {
            return Err(crate::AppError::usage("ask a question"));
        }
        Ok(())
    }
}

/// Mashy's lookups, in the order the model is offered them. Every lookup
/// only reads history; the gateway refuses a request offering any other.
pub const CHAT_LOOKUPS: [&str; 20] = [
    "search",
    "chats",
    "activity",
    "read_chat",
    "read_message",
    "status",
    "docs",
    "memories",
    "notes",
    "chapter_notes",
    "time",
    "coverage",
    "resume_context",
    "explain_failure",
    "decision_history",
    "trace_change",
    "project_brief",
    "decision_follow_through",
    "recurring_failures",
    "compare_periods",
];

/// The one lookup a report section's writer is offered.
pub const SECTION_LOOKUP: &str = "lookup";
/// A terminal response to a calling agent. It executes no lookup.
pub const FINISH_HANDOFF: &str = "finish_handoff";

/// Whether the gateway lets a request offer the lookup `name`.
pub fn offered(name: &str) -> bool {
    matches!(name, SECTION_LOOKUP | FINISH_HANDOFF | "ask") || CHAT_LOOKUPS.contains(&name)
}

/// The upstream's dialect, as the gateway's address names it: requests to
/// `/v1/assistant/{dialect}` are built for that dialect and forwarded as
/// they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Dialect {
    /// Any `OpenAI`-compatible service.
    Openai,
    /// `OpenRouter`, which takes its own provider routing settings.
    Openrouter,
}

impl Dialect {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Openai => "openai",
            Self::Openrouter => "openrouter",
        }
    }

    /// The dialect of the upstream at `base_url`: `OpenRouter` on its own
    /// host, else the `OpenAI` baseline.
    pub fn of(base_url: &str) -> Self {
        let openrouter =
            reqwest::Url::parse(base_url).is_ok_and(|url| url.host_str() == Some("openrouter.ai"));
        if openrouter {
            Self::Openrouter
        } else {
            Self::Openai
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Openai, Self::Openrouter]
            .into_iter()
            .find(|dialect| dialect.as_str() == text)
    }
}

/// Whether the service makes model requests for this machine's group, with
/// which models, and what the group spent through it this month (UTC).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct AssistantStatus {
    /// Configured for this group, with its key present.
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The model that writes reflections: its own, else `model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflection_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflection_max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialect: Option<Dialect>,
    /// Why the service makes no requests for this group, when it does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<AssistantSpend>,
}

/// What a group's model requests spent this month, and its limits.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct AssistantSpend {
    pub input_tokens: u64,
    /// Of `input_tokens`, those the model service read from its prompt
    /// cache, as it reported them. Absent from services before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u64>,
    pub output_tokens: u64,
    /// Dollars: charged where the service reported it, else estimated from
    /// its listed prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Whether any of it is an estimate.
    pub cost_estimated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_limit: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_limit_usd: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialect_is_openrouter_on_its_exact_host_only() {
        for (url, expected) in [
            ("https://openrouter.ai/api/v1", Dialect::Openrouter),
            ("https://OPENROUTER.AI/api/v1/", Dialect::Openrouter),
            ("https://openrouter.ai.example.com/v1", Dialect::Openai),
            ("http://127.0.0.1:1234/v1", Dialect::Openai),
        ] {
            assert_eq!(Dialect::of(url), expected, "{url}");
        }
        assert_eq!(Dialect::parse("openrouter"), Some(Dialect::Openrouter));
        assert_eq!(Dialect::parse("anthropic"), None);
        assert!(offered("search") && offered("lookup") && !offered("shell"));
    }
}
