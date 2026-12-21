//! The model behind the dashboard's assistant, as the node names it. The Mash
//! service makes every model request with its own key: the service on this
//! computer is configured from this table (its gateway, and annotation when
//! `annotate` opts in, within `background`'s limits when that opts in too),
//! and the dashboard asks the service, sending only the machine's credential.
//! Here `enabled` still switches Mashy off for this machine.
use crate::AppError;
use mash_model::assistant_tools::{ToolSets, validate_sets};
use serde::{Deserialize, Serialize};

/// Any service that speaks the `OpenAI` chat-completions format: a provider's
/// own API, a gateway such as `OpenRouter`, or a model server on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Assistant {
    /// The API's base, such as `https://openrouter.ai/api/v1`; requests go to
    /// `chat/completions` beneath it.
    pub base_url: String,
    /// The environment variable that holds the API key.
    pub token_env: String,
    /// The model's name as that service knows it.
    pub model: String,
    /// The model that writes monthly reflections, when it should be another,
    /// usually stronger, one than `model`, which answers chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflection_model: Option<String>,
    /// Reply tokens per reflection request, including reasoning; defaults to 24,000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflection_max_tokens: Option<u32>,
    /// Optional reasoning effort shared by Mashy's model requests; it does
    /// not reach annotation, which has `annotation_reasoning_effort`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
    /// Optional budget of reasoning tokens per request instead of an effort
    /// (`OpenRouter` takes it; elsewhere it bounds only the reply allowance).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_reasoning_tokens: Option<u32>,
    /// False keeps the assistant off while its service stays configured.
    #[serde(default = "on")]
    pub enabled: bool,
    /// Lets the Mash service on this computer annotate chats with this same
    /// service, model and key when the person starts a run. A separate
    /// opt-in from the assistant: the chats' dialogue is sent from the service.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub annotate: bool,
    /// How much the model reasons when the service here annotates: off
    /// (`none`) unless set, whatever `reasoning_effort` says for Mashy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotation_reasoning_effort: Option<ReasoningEffort>,
    /// Lets that service keep chats annotated in the background as they go
    /// quiet, within these limits; needs `annotate`. Off when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
    /// Named read-only tool descriptors reused by callers of the local service.
    #[serde(default, skip_serializing_if = "ToolSets::is_empty")]
    pub tool_sets: ToolSets,
}

/// Background annotation's opt-in: the spend limits it never passes and
/// how long a chat must be quiet first. Its presence is the opt-in, so it
/// cannot be on without both token limits.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Background {
    /// Tokens, input and output together, it may spend in a calendar day (UTC).
    pub daily_token_limit: u64,
    /// Tokens it may spend in a calendar month (UTC).
    pub monthly_token_limit: u64,
    /// Minutes a chat must be quiet before it is annotated.
    #[serde(default = "default_idle")]
    pub idle_minutes: u32,
    /// Dollars it may spend in a calendar day and month (UTC), counted from
    /// what the service charged where it reports it and from its listed
    /// prices otherwise. Optional: the token limits always hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_cost_limit_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monthly_cost_limit_usd: Option<f64>,
}

// A validated configuration holds no NaN, so its dollar limits compare as
// equal to themselves.
impl Eq for Background {}

const fn default_idle() -> u32 {
    60
}

impl Background {
    /// What the dashboard offers when it is first switched on.
    pub const OFFERED: Self = Self {
        daily_token_limit: 200_000,
        monthly_token_limit: 2_000_000,
        idle_minutes: 60,
        daily_cost_limit_usd: None,
        monthly_cost_limit_usd: None,
    };

    pub fn validate(&self, table: &str) -> Result<(), AppError> {
        if !(1_000..=10_000_000_000).contains(&self.daily_token_limit)
            || !(1_000..=100_000_000_000).contains(&self.monthly_token_limit)
        {
            return Err(AppError::configuration(format!(
                "{table} background token limits must be at least 1000; daily at most 10000000000 and monthly at most 100000000000"
            )));
        }
        if self.daily_token_limit > self.monthly_token_limit {
            return Err(AppError::configuration(format!(
                "{table} background daily_token_limit must not exceed monthly_token_limit"
            )));
        }
        for (name, limit) in [
            ("daily_cost_limit_usd", self.daily_cost_limit_usd),
            ("monthly_cost_limit_usd", self.monthly_cost_limit_usd),
        ] {
            if limit.is_some_and(|limit| !(0.01..=100_000.0).contains(&limit)) {
                return Err(AppError::configuration(format!(
                    "{table} background {name} must be between 0.01 and 100000 dollars"
                )));
            }
        }
        if let (Some(daily), Some(monthly)) =
            (self.daily_cost_limit_usd, self.monthly_cost_limit_usd)
            && daily > monthly
        {
            return Err(AppError::configuration(format!(
                "{table} background daily_cost_limit_usd must not exceed monthly_cost_limit_usd"
            )));
        }
        if !(5..=10_080).contains(&self.idle_minutes) {
            return Err(AppError::configuration(format!(
                "{table} background idle_minutes must be between 5 and 10080"
            )));
        }
        Ok(())
    }
}

/// Portable effort levels understood by compatible model services.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningEffort {
    None,
    Low,
    Medium,
    High,
}

const fn on() -> bool {
    true
}

impl Assistant {
    pub fn validate(&self) -> Result<(), AppError> {
        validate_sets(&self.tool_sets)?;
        super::embeddings::validate_service(&self.base_url, &self.token_env, "assistant")?;
        if !(1..=100_000).contains(&self.reflection_max_tokens()) {
            return Err(AppError::configuration(
                "assistant reflection_max_tokens must be between 1 and 100000",
            ));
        }
        if self.model.trim().is_empty() || self.model.len() > 200 {
            return Err(AppError::configuration(
                "assistant model must be a name of at most 200 characters",
            ));
        }
        super::Reasoning::configured(
            self.reasoning_effort,
            self.max_reasoning_tokens,
            "assistant",
        )?;
        if let Some(background) = &self.background {
            if !self.annotate {
                return Err(AppError::configuration(
                    "assistant background needs annotate = true",
                ));
            }
            background.validate("assistant")?;
        }
        if self
            .reflection_model
            .as_ref()
            .is_some_and(|model| model.trim().is_empty() || model.len() > 200)
        {
            return Err(AppError::configuration(
                "assistant reflection_model must be a name of at most 200 characters",
            ));
        }
        Ok(())
    }

    /// What its requests ask of the model's reasoning.
    pub const fn reasoning(&self) -> super::Reasoning {
        super::Reasoning {
            effort: self.reasoning_effort,
            max_tokens: self.max_reasoning_tokens,
        }
    }

    /// The model that writes reflections: `reflection_model`, or `model`.
    pub fn reflection_model(&self) -> &str {
        self.reflection_model.as_deref().unwrap_or(&self.model)
    }

    /// The output allowance for each reflection request, including reasoning.
    pub fn reflection_max_tokens(&self) -> u32 {
        self.reflection_max_tokens.unwrap_or(24_000)
    }

    /// The API key: the variable `token_env` names, or the copy saved for it
    /// under Mash's own directory, which a supervised dashboard can read
    /// without a change to its service.
    pub fn token(&self) -> Option<String> {
        super::secret(&self.token_env)
    }

    /// Where the service lists the models it offers.
    pub fn models_endpoint(&self) -> String {
        format!("{}/models", self.base_url.trim_end_matches('/'))
    }

    /// Where chat requests are sent.
    pub fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.base_url.trim_end_matches('/'))
    }
}

#[cfg(test)]
mod tests {
    use super::Assistant;

    fn assistant(base_url: &str, token_env: &str, model: &str) -> Assistant {
        Assistant {
            base_url: base_url.into(),
            token_env: token_env.into(),
            model: model.into(),
            reflection_model: None,
            reflection_max_tokens: None,
            reasoning_effort: None,
            max_reasoning_tokens: None,
            enabled: true,
            annotate: false,
            annotation_reasoning_effort: None,
            background: None,
            tool_sets: super::ToolSets::new(),
        }
    }

    #[test]
    fn a_gateway_or_a_local_server_is_accepted_and_plain_http_elsewhere_is_not() {
        let gateway = assistant("https://openrouter.ai/api/v1", "MASH_ASSISTANT_KEY", "a/b");
        gateway.validate().unwrap();
        assert_eq!(
            gateway.endpoint(),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        let local = assistant("http://127.0.0.1:11434/v1/", "OLLAMA_KEY", "llama");
        local.validate().unwrap();
        assert_eq!(
            local.endpoint(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        for refused in [
            assistant("http://example.com/v1", "KEY", "model"),
            assistant("https://user:secret@example.com/v1", "KEY", "model"),
            assistant("https://example.com/v1", "not a name", "model"),
            assistant("https://example.com/v1", "KEY", " "),
        ] {
            assert!(refused.validate().is_err(), "{refused:?}");
        }
    }

    #[test]
    fn reflection_allowance_is_optional_and_bounded() {
        let text = "version = 1\nproviders = {}\n[assistant]\nbase_url = 'https://x.test/v1'\ntoken_env = 'KEY'\nmodel = 'a/b'\n";
        let parse = |text: &str| super::super::document::parse_document(text.as_bytes());
        assert_eq!(
            parse(text)
                .unwrap()
                .assistant
                .unwrap()
                .reflection_max_tokens(),
            24_000
        );
        for tokens in [1, 24_000, 100_000] {
            let configured = format!("{text}reflection_max_tokens = {tokens}\n");
            assert_eq!(
                parse(&configured)
                    .unwrap()
                    .assistant
                    .unwrap()
                    .reflection_max_tokens(),
                tokens
            );
        }
        for tokens in ["0", "100001", "-1", "1.5", "'100000'"] {
            assert!(parse(&format!("{text}reflection_max_tokens = {tokens}\n")).is_err());
        }
    }

    #[test]
    fn the_table_is_strict_and_optional() {
        let with = "version = 1\nproviders = {}\n[assistant]\nbase_url = 'https://openrouter.ai/api/v1'\ntoken_env = 'KEY'\nmodel = 'a/b'\n";
        let parsed = super::super::document::parse_document(with.as_bytes()).unwrap();
        let assistant = parsed.assistant.unwrap();
        assert_eq!(assistant.model, "a/b");
        assert_eq!(assistant.reasoning_effort, None);
        for (name, effort) in [
            ("none", super::ReasoningEffort::None),
            ("low", super::ReasoningEffort::Low),
            ("medium", super::ReasoningEffort::Medium),
            ("high", super::ReasoningEffort::High),
        ] {
            let configured = format!("{with}reasoning_effort = '{name}'\n");
            let parsed = super::super::document::parse_document(configured.as_bytes()).unwrap();
            assert_eq!(parsed.assistant.unwrap().reasoning_effort, Some(effort));
        }
        let invalid = format!("{with}reasoning_effort = 'unbounded'\n");
        assert!(super::super::document::parse_document(invalid.as_bytes()).is_err());
        let budget = format!("{with}max_reasoning_tokens = 2000\n");
        let parsed = super::super::document::parse_document(budget.as_bytes()).unwrap();
        assert_eq!(parsed.assistant.unwrap().max_reasoning_tokens, Some(2_000));
        for refused in [
            "max_reasoning_tokens = 10\n",
            "max_reasoning_tokens = 2000\nreasoning_effort = 'low'\n",
        ] {
            let text = format!("{with}{refused}");
            assert!(super::super::document::parse_document(text.as_bytes()).is_err());
        }
        // The assistant is on unless the file says otherwise.
        assert!(assistant.enabled);
        let off = format!("{with}enabled = false\n");
        let parsed = super::super::document::parse_document(off.as_bytes()).unwrap();
        assert!(!parsed.assistant.unwrap().enabled);
        let without =
            super::super::document::parse_document(b"version = 1\nproviders = {}\n").unwrap();
        assert!(without.assistant.is_none());
        assert_eq!(assistant.reflection_model(), "a/b");
        let stronger = format!("{with}reflection_model = 'c/d'\n");
        let parsed = super::super::document::parse_document(stronger.as_bytes()).unwrap();
        assert_eq!(parsed.assistant.unwrap().reflection_model(), "c/d");
        let blank = format!("{with}reflection_model = ' '\n");
        assert!(super::super::document::parse_document(blank.as_bytes()).is_err());
        let unknown = format!("{with}api_key = 'sk-secret'\n");
        assert!(super::super::document::parse_document(unknown.as_bytes()).is_err());
    }
}
