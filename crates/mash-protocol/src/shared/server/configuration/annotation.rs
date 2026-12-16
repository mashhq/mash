//! `[annotation]`: the model service the server's annotator sends chats'
//! dialogue to, and the groups that opted in with their limits. Absent, or
//! for a group it does not name, nothing is ever annotated. The key is read
//! from the environment variable it names, like every server credential, or
//! from the copy saved under Mash's own directory. The service on the
//! person's computer writes this table from the node's `[assistant]` when it
//! sets `annotate = true`; a shared server names it in its own configuration.
//! Annotation is a separate opt-in from a dashboard's `[assistant]`: it
//! sends chats' text from the service and spends per group. A group's
//! `background` table is a further opt-in: the service then annotates its
//! chats by itself as they go quiet, within that table's daily and monthly
//! limits and only for a version the person approved.
use super::env_name;
use crate::AppError;
use crate::config::{Reasoning, ReasoningEffort};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Annotation {
    /// An OpenAI-compatible API base, such as `https://openrouter.ai/api/v1`.
    pub base_url: String,
    /// The environment variable that holds the service's key.
    pub token_env: String,
    /// The model's name as that service knows it.
    pub model: String,
    /// How much the model reasons: `none` (off), `low`, `medium` or `high`
    /// ([`DEFAULT_EFFORT`] unless this or `max_reasoning_tokens` is set);
    /// set this or `max_reasoning_tokens`, not both.
    #[serde(default)]
    pub reasoning_effort: Option<ReasoningEffort>,
    /// A budget of reasoning tokens sent instead of an effort, as
    /// `OpenRouter`'s `reasoning.max_tokens`. Providers may reason past it,
    /// so it is what an estimate counts on, not what a request may take.
    #[serde(default)]
    pub max_reasoning_tokens: Option<u32>,
    /// Tokens each request's reply allowance holds for reasoning beside its
    /// reply's own room: [`DEFAULT_REASONING_HEADROOM`] when the model is
    /// asked to reason, none with reasoning off, unless set. A reply is not
    /// cut off by reasoning past its budget, and what a request can cost,
    /// which the run holds before sending it, is its reply room plus this.
    #[serde(default)]
    pub reasoning_headroom_tokens: Option<u32>,
    /// The most reply tokens any one request may take, reasoning included.
    #[serde(default = "default_reply_tokens")]
    pub max_reply_tokens: u32,
    /// The groups that may annotate, each with its limits.
    pub groups: HashMap<String, GroupAnnotation>,
}

/// One group's opt-in and spend limits.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupAnnotation {
    /// Chats one run may send.
    #[serde(default = "default_run")]
    pub max_chats_per_run: u32,
    /// Tokens the group's runs may spend in a calendar month (UTC), input
    /// and output together; unlimited when absent.
    #[serde(default)]
    pub monthly_token_limit: Option<u64>,
    /// Chats one run sends at once.
    #[serde(default = "default_concurrency")]
    pub concurrency: u32,
    /// Keep the group's chats annotated in the background as they go quiet,
    /// within these daily and monthly token limits (counted over background
    /// runs; `monthly_token_limit` still bounds every run). Off when absent.
    #[serde(default)]
    pub background: Option<crate::config::Background>,
    /// How far past its approved estimate a run the person or their agent
    /// started may spend, in percent, before it stops admitting chats.
    #[serde(default = "default_margin")]
    pub estimate_margin_percent: u32,
}

/// How far past its approved estimate work may spend, in percent, unless a
/// group's configuration says otherwise.
pub const DEFAULT_ESTIMATE_MARGIN_PERCENT: u32 = 20;

const fn default_margin() -> u32 {
    DEFAULT_ESTIMATE_MARGIN_PERCENT
}

const fn default_concurrency() -> u32 {
    4
}

/// Chats a run may send at once, whatever a group's configuration says.
pub const MAX_CONCURRENCY: u32 = 16;

/// The ceiling on any one request's reply, reasoning included; each pass
/// asks for its reply's room plus the reasoning limit, below this.
const fn default_reply_tokens() -> u32 {
    16_000
}

/// What annotation asks of the model's reasoning unless configured: none.
/// On the planted check, reasoning off recovered as much as effort `low`
/// per chat annotated, failed no more often and cost about a fifth as much
/// (see "What annotation costs" in `docs/insights.md`).
pub const DEFAULT_EFFORT: ReasoningEffort = ReasoningEffort::None;

/// Tokens a request's reply allowance holds for reasoning unless configured.
/// Providers do not hold a model to a reasoning budget: a run asking for
/// 2,000 saw requests reason through 3,500 and lose their reply, so the
/// allowance leaves room well past what a request usually reasons.
pub const DEFAULT_REASONING_HEADROOM: u32 = 8_000;

/// Reasoning tokens an estimate counts on per request for an effort, before
/// runs measured any: about what a run at effort `low` reasoned on average.
const fn expected(effort: ReasoningEffort) -> u32 {
    match effort {
        ReasoningEffort::None => 0,
        ReasoningEffort::Low => 2_000,
        ReasoningEffort::Medium => 4_000,
        ReasoningEffort::High => 6_000,
    }
}

const fn default_run() -> u32 {
    200
}

impl Annotation {
    pub(super) fn validate(&self) -> Result<(), AppError> {
        crate::config::validate_service(&self.base_url, &self.token_env, "annotation")?;
        env_name(&self.token_env)?;
        if self.model.trim().is_empty() || self.model.len() > 200 {
            return Err(AppError::configuration(
                "annotation model must be a name of at most 200 characters",
            ));
        }
        if !(1_000..=64_000).contains(&self.max_reply_tokens) {
            return Err(AppError::configuration(
                "annotation max_reply_tokens must be between 1000 and 64000",
            ));
        }
        Reasoning::configured(
            self.reasoning_effort,
            self.max_reasoning_tokens,
            "annotation",
        )?;
        if self.reasoning_headroom_tokens.is_some_and(|headroom| {
            !crate::config::REASONING_TOKENS.contains(&headroom)
                || headroom >= self.max_reply_tokens
        }) || self.reasoning_headroom() >= self.max_reply_tokens
        {
            return Err(AppError::configuration(format!(
                "annotation reasoning_headroom_tokens must be between {} and {}, and below max_reply_tokens",
                crate::config::REASONING_TOKENS.start(),
                crate::config::REASONING_TOKENS.end()
            )));
        }
        if self
            .max_reasoning_tokens
            .is_some_and(|budget| budget > self.reasoning_headroom())
        {
            return Err(AppError::configuration(
                "annotation max_reasoning_tokens must be at most reasoning_headroom_tokens",
            ));
        }
        for (group, limits) in &self.groups {
            crate::config::validate_identifier(group, "group_id")?;
            let most =
                u32::try_from(crate::shared::protocol::annotations::MAX_RUN).unwrap_or(u32::MAX);
            if !(1..=most).contains(&limits.max_chats_per_run) {
                return Err(AppError::configuration(format!(
                    "annotation max_chats_per_run must be between 1 and {most}"
                )));
            }
            if !(1..=MAX_CONCURRENCY).contains(&limits.concurrency) {
                return Err(AppError::configuration(format!(
                    "annotation concurrency must be between 1 and {MAX_CONCURRENCY}"
                )));
            }
            if limits.estimate_margin_percent > 200 {
                return Err(AppError::configuration(
                    "annotation estimate_margin_percent must be between 0 and 200",
                ));
            }
            if let Some(background) = &limits.background {
                background.validate("annotation")?;
            }
        }
        Ok(())
    }

    /// Tokens each request's reply allowance holds for reasoning:
    /// `reasoning_headroom_tokens`, else [`DEFAULT_REASONING_HEADROOM`] when
    /// the model is asked to reason and none with reasoning off.
    pub fn reasoning_headroom(&self) -> u32 {
        self.reasoning_headroom_tokens.unwrap_or_else(|| {
            if self.reasoning().effort == Some(ReasoningEffort::None) {
                0
            } else {
                DEFAULT_REASONING_HEADROOM
            }
        })
    }

    /// Reasoning tokens an estimate counts on per request: the budget, or
    /// about what the effort usually takes; none with reasoning off.
    pub fn expected_reasoning(&self) -> u32 {
        match (self.max_reasoning_tokens, self.reasoning_effort) {
            (Some(budget), _) => budget,
            (None, effort) => expected(effort.unwrap_or(DEFAULT_EFFORT)),
        }
    }

    /// What requests ask of the model's reasoning: the configured budget or
    /// effort, else [`DEFAULT_EFFORT`].
    pub fn reasoning(&self) -> Reasoning {
        match self.max_reasoning_tokens {
            Some(budget) => Reasoning {
                effort: None,
                max_tokens: Some(budget),
            },
            None => Reasoning {
                effort: Some(self.reasoning_effort.unwrap_or(DEFAULT_EFFORT)),
                max_tokens: None,
            },
        }
    }

    /// The group's limits, when it opted in.
    pub fn group(&self, group: &str) -> Option<&GroupAnnotation> {
        self.groups.get(group)
    }

    /// The service's key: its environment variable, or the copy saved under
    /// Mash's own directory, where a local service finds the key the person
    /// saved for Mashy.
    pub fn token(&self) -> Result<String, AppError> {
        crate::config::secret(&self.token_env).ok_or_else(|| {
            AppError::configuration(format!(
                "set {} to the annotation service's key",
                self.token_env
            ))
        })
    }

    /// The service's host, as runs record it.
    pub fn host(&self) -> String {
        reqwest::Url::parse(&self.base_url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Configuration;

    const BASE: &str = "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n";

    #[test]
    fn annotation_is_off_unless_configured_and_names_its_groups() {
        let off: Configuration = toml::from_str(BASE).unwrap();
        assert!(off.annotation.is_none());
        let on: Configuration = toml::from_str(&format!(
            "{BASE}[annotation]\nbase_url='https://openrouter.ai/api/v1'\ntoken_env='MASH_ANNOTATION_KEY'\nmodel='fixture/model'\n[annotation.groups.personal]\nmonthly_token_limit=2000000\n"
        ))
        .unwrap();
        let annotation = on.annotation.as_ref().unwrap();
        annotation.validate().unwrap();
        assert_eq!(annotation.host(), "openrouter.ai");
        assert_eq!(annotation.group("personal").unwrap().max_chats_per_run, 200);
        assert_eq!(annotation.group("personal").unwrap().concurrency, 4);
        assert!(annotation.group("work").is_none());
        assert!(annotation.group("personal").unwrap().background.is_none());
        assert_eq!(
            annotation
                .group("personal")
                .unwrap()
                .estimate_margin_percent,
            20
        );
        // Reasoning off holds no headroom; an effort does.
        assert_eq!(annotation.reasoning_headroom(), 0);
        assert_eq!(annotation.expected_reasoning(), 0);
        assert_eq!(annotation.reasoning().effort, Some(super::DEFAULT_EFFORT));
        assert_eq!(annotation.reasoning().max_tokens, None);
        let effort: Configuration = toml::from_str(&format!(
            "{BASE}[annotation]\nbase_url='https://openrouter.ai/api/v1'\ntoken_env='K'\nmodel='m'\nreasoning_effort='low'\ngroups={{}}\n"
        ))
        .unwrap();
        let effort = effort.annotation.unwrap();
        effort.validate().unwrap();
        assert_eq!(effort.reasoning().max_tokens, None);
        assert_eq!(effort.expected_reasoning(), 2_000);
        assert_eq!(
            effort.reasoning_headroom(),
            super::DEFAULT_REASONING_HEADROOM
        );
        let budget: Configuration = toml::from_str(&format!(
            "{BASE}[annotation]\nbase_url='https://openrouter.ai/api/v1'\ntoken_env='K'\nmodel='m'\nmax_reasoning_tokens=3000\nreasoning_headroom_tokens=6000\ngroups={{}}\n"
        ))
        .unwrap();
        let budget = budget.annotation.unwrap();
        budget.validate().unwrap();
        assert_eq!(budget.reasoning().max_tokens, Some(3_000));
        assert_eq!(
            (budget.expected_reasoning(), budget.reasoning_headroom()),
            (3_000, 6_000)
        );
        let background: Configuration = toml::from_str(&format!(
            "{BASE}[annotation]\nbase_url='https://openrouter.ai/api/v1'\ntoken_env='K'\nmodel='m'\n[annotation.groups.personal.background]\ndaily_token_limit=10000\nmonthly_token_limit=100000\n"
        ))
        .unwrap();
        let background = background.annotation.unwrap();
        background.validate().unwrap();
        let limits = background.group("personal").unwrap().background.unwrap();
        assert_eq!(
            (limits.daily_token_limit, limits.idle_minutes),
            (10_000, 60)
        );
        for refused in [
            "[annotation]\nbase_url='http://example.com/v1'\ntoken_env='K'\nmodel='m'\ngroups={}\n",
            "[annotation]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\ngroups={personal={max_chats_per_run=0}}\n",
            "[annotation]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel=' '\ngroups={}\n",
            "[annotation]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\ngroups={personal={concurrency=0}}\n",
            "[annotation]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\ngroups={personal={background={daily_token_limit=9000,monthly_token_limit=5000}}}\n",
            "[annotation]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nmax_reasoning_tokens=500\ngroups={}\n",
            "[annotation]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nmax_reasoning_tokens=4000\nreasoning_effort='low'\ngroups={}\n",
            "[annotation]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nmax_reasoning_tokens=8000\nmax_reply_tokens=8000\ngroups={}\n",
            "[annotation]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nreasoning_headroom_tokens=500\ngroups={}\n",
            "[annotation]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nmax_reasoning_tokens=9000\ngroups={}\n",
        ] {
            let config: Configuration = toml::from_str(&format!("{BASE}{refused}")).unwrap();
            assert!(config.annotation.unwrap().validate().is_err(), "{refused}");
        }
        assert!(
            toml::from_str::<Configuration>(&format!(
                "{BASE}[annotation]\nbase_url='https://example.com/v1'\ntoken_env='K'\nmodel='m'\nkey='secret'\ngroups={{}}\n"
            ))
            .is_err()
        );
    }
}
