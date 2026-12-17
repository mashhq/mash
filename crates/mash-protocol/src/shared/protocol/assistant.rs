//! The service's model gateway: every language-model request Mash makes for
//! the dashboard (Mashy's answers, a report's sections and Your month, an
//! interpretation, a question's steps) goes through the service, which adds
//! its own key. A machine sends only its own credential. The gateway speaks
//! the configured upstream's own `OpenAI`-compatible dialect, so a request is
//! forwarded as the client built it, within the service's rules: the models
//! it names, the lookups listed here and no others, a reply allowance and the
//! group's monthly limits.
use crate::config::ReasoningEffort;
use serde::{Deserialize, Serialize};

/// Mashy's lookups, in the order the model is offered them. Every lookup
/// only reads history; the gateway refuses a request offering any other.
pub const LOOKUPS: [&str; 13] = [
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
    "ask",
];

/// The one lookup a report section's writer is offered.
pub const SECTION_LOOKUP: &str = "lookup";

/// Whether the gateway lets a request offer the lookup `name`.
pub fn offered(name: &str) -> bool {
    name == SECTION_LOOKUP || LOOKUPS.contains(&name)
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
