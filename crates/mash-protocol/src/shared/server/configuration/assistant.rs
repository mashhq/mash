//! `[assistant]`: the model service the server's gateway sends every
//! language-model request of the dashboard to, with the service's own key,
//! and the groups whose machines may use it, each with its monthly limits.
//! Absent, or for a group it does not name, the gateway makes no request.
//! The key is read from the environment variable it names, like every
//! server credential, or from the copy saved under Mash's own directory;
//! machines never hold it. The service on the person's computer writes this
//! table from the node's `[assistant]`; a shared server names it in its own
//! configuration.
use super::env_name;
use crate::AppError;
use crate::config::{Decisions, Reasoning, ReasoningEffort};
use crate::shared::protocol::assistant::Dialect;
use mash_model::assistant_tools::{ToolSets, validate_sets};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assistant {
    /// An `OpenAI`-compatible API base, such as `https://openrouter.ai/api/v1`.
    pub base_url: String,
    /// The environment variable that holds the service's key.
    pub token_env: String,
    /// The model that answers chat, as that service knows it.
    pub model: String,
    /// The model that writes reflections, when it is another.
    #[serde(default)]
    pub reflection_model: Option<String>,
    /// Reply tokens per reflection request, reasoning included.
    #[serde(default = "default_reflection_tokens")]
    pub reflection_max_tokens: u32,
    /// Set on every request the gateway forwards, whatever a client asked.
    #[serde(default)]
    pub reasoning_effort: Option<ReasoningEffort>,
    /// A budget of reasoning tokens set on every request instead of an
    /// effort: `OpenRouter`'s `reasoning.max_tokens`. Other services take no
    /// budget, so it is not sent to them.
    #[serde(default)]
    pub max_reasoning_tokens: Option<u32>,
    /// The groups that may use it, each with its limits.
    pub groups: HashMap<String, GroupAssistant>,
}

/// One group's opt-in and spend limits, counted over a calendar month (UTC).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupAssistant {
    /// Approved tool declarations reusable by callers authenticated for this group.
    #[serde(default)]
    pub tool_sets: Arc<ToolSets>,
    /// Tokens, input and output together; unlimited when absent.
    #[serde(default)]
    pub monthly_token_limit: Option<u64>,
    /// Dollars, counted from what the service charged where it reports it
    /// and from its listed prices otherwise; unlimited when absent.
    #[serde(default)]
    pub monthly_cost_limit_usd: Option<f64>,
    /// Optional friction scorer for this group's report writing.
    #[serde(default)]
    pub decisions: Option<Decisions>,
}

const fn default_reflection_tokens() -> u32 {
    24_000
}

fn named(model: &str) -> bool {
    !model.trim().is_empty() && model.len() <= 200
}

impl Assistant {
    pub(super) fn validate(&self) -> Result<(), AppError> {
        crate::config::validate_service(&self.base_url, &self.token_env, "assistant")?;
        env_name(&self.token_env)?;
        if !named(&self.model) || !self.reflection_model.as_deref().is_none_or(named) {
            return Err(AppError::configuration(
                "assistant model and reflection_model must be names of at most 200 characters",
            ));
        }
        if !(1..=100_000).contains(&self.reflection_max_tokens) {
            return Err(AppError::configuration(
                "assistant reflection_max_tokens must be between 1 and 100000",
            ));
        }
        Reasoning::configured(
            self.reasoning_effort,
            self.max_reasoning_tokens,
            "assistant",
        )?;
        for (group, limits) in &self.groups {
            crate::config::validate_identifier(group, "group_id")?;
            validate_sets(&limits.tool_sets)?;
            if let Some(decisions) = &limits.decisions {
                decisions.validate()?;
            }
            if limits
                .monthly_token_limit
                .is_some_and(|limit| !(1_000..=100_000_000_000).contains(&limit))
            {
                return Err(AppError::configuration(
                    "assistant monthly_token_limit must be between 1000 and 100000000000",
                ));
            }
            if limits
                .monthly_cost_limit_usd
                .is_some_and(|limit| !(0.01..=100_000.0).contains(&limit))
            {
                return Err(AppError::configuration(
                    "assistant monthly_cost_limit_usd must be between 0.01 and 100000 dollars",
                ));
            }
        }
        Ok(())
    }

    /// The group's limits, when its machines may use the gateway.
    pub fn group(&self, group: &str) -> Option<&GroupAssistant> {
        self.groups.get(group)
    }

    /// The model that writes reflections: `reflection_model`, or `model`.
    pub fn reflection_model(&self) -> &str {
        self.reflection_model.as_deref().unwrap_or(&self.model)
    }

    /// Whether a request may name `model`.
    pub fn serves(&self, model: &str) -> bool {
        model == self.model || model == self.reflection_model()
    }

    /// What every forwarded request asks of the model's reasoning.
    pub const fn reasoning(&self) -> Reasoning {
        Reasoning {
            effort: self.reasoning_effort,
            max_tokens: self.max_reasoning_tokens,
        }
    }

    /// The most reply tokens one request may ask for.
    pub fn reply_cap(&self) -> u32 {
        self.reflection_max_tokens.max(16_000)
    }

    /// The upstream's dialect.
    pub fn dialect(&self) -> Dialect {
        Dialect::of(&self.base_url)
    }

    /// The service's key: its environment variable, or the copy saved under
    /// Mash's own directory, where a local service finds the key the person
    /// saved for Mashy.
    pub fn token(&self) -> Result<String, AppError> {
        crate::config::secret(&self.token_env).ok_or_else(|| {
            AppError::configuration(format!(
                "set {} to the assistant service's key",
                self.token_env
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Configuration;
    use super::Dialect;

    const BASE: &str = "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n";

    fn parsed(table: &str) -> Configuration {
        toml::from_str(&format!("{BASE}{table}")).unwrap()
    }

    #[test]
    fn the_gateway_is_off_unless_configured_and_names_its_groups_and_limits() {
        assert!(parsed("").assistant.is_none());
        let on = parsed(
            "[assistant]\nbase_url='https://openrouter.ai/api/v1'\ntoken_env='MASH_ASSISTANT_KEY'\nmodel='fixture/chat'\nreflection_model='fixture/writer'\nreasoning_effort='low'\n[assistant.groups.personal]\nmonthly_token_limit=2000000\nmonthly_cost_limit_usd=5.0\n[assistant.groups.work]\n",
        );
        let assistant = on.assistant.unwrap();
        assistant.validate().unwrap();
        assert_eq!(assistant.dialect(), Dialect::Openrouter);
        assert_eq!(assistant.reflection_max_tokens, 24_000);
        assert_eq!(assistant.reply_cap(), 24_000);
        assert!(assistant.serves("fixture/chat") && assistant.serves("fixture/writer"));
        assert!(!assistant.serves("fixture/other"));
        let personal = assistant.group("personal").unwrap();
        assert_eq!(personal.monthly_token_limit, Some(2_000_000));
        assert_eq!(personal.monthly_cost_limit_usd, Some(5.0));
        assert!(
            assistant
                .group("work")
                .unwrap()
                .monthly_token_limit
                .is_none()
        );
        assert!(assistant.group("absent").is_none());
        let small = parsed(
            "[assistant]\nbase_url='http://127.0.0.1:9/v1'\ntoken_env='K'\nmodel='m'\nreflection_max_tokens=4000\ngroups={}\n",
        )
        .assistant
        .unwrap();
        small.validate().unwrap();
        assert_eq!(small.dialect(), Dialect::Openai);
        assert_eq!(small.reply_cap(), 16_000);
        assert_eq!(small.reflection_model(), "m");
        let budget = parsed(
            "[assistant]\nbase_url='https://openrouter.ai/api/v1'\ntoken_env='K'\nmodel='m'\nmax_reasoning_tokens=3000\ngroups={}\n",
        )
        .assistant
        .unwrap();
        budget.validate().unwrap();
        assert_eq!(budget.reasoning().max_tokens, Some(3_000));
        assert_eq!(budget.reasoning().effort, None);
    }

    #[test]
    fn a_gateway_configuration_out_of_range_or_with_unknown_keys_is_refused() {
        for refused in [
            "[assistant]\nbase_url='http://example.com/v1'\ntoken_env='K'\nmodel='m'\ngroups={}\n",
            "[assistant]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel=' '\ngroups={}\n",
            "[assistant]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nreflection_model=''\ngroups={}\n",
            "[assistant]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nreflection_max_tokens=0\ngroups={}\n",
            "[assistant]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\ngroups={personal={monthly_token_limit=10}}\n",
            "[assistant]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\ngroups={personal={monthly_cost_limit_usd=0.0}}\n",
            "[assistant]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\ngroups={'bad group'={}}\n",
            "[assistant]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nmax_reasoning_tokens=10\ngroups={}\n",
            "[assistant]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nmax_reasoning_tokens=2000\nreasoning_effort='low'\ngroups={}\n",
        ] {
            assert!(
                parsed(refused).assistant.unwrap().validate().is_err(),
                "{refused}"
            );
        }
        for unknown in [
            "[assistant]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nkey='secret'\ngroups={}\n",
            "[assistant]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\ngroups={personal={daily_token_limit=5000}}\n",
        ] {
            assert!(
                toml::from_str::<Configuration>(&format!("{BASE}{unknown}")).is_err(),
                "{unknown}"
            );
        }
    }
}
