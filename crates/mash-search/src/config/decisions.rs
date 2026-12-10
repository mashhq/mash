//! The decision service that judges friction in Your month. There is none
//! unless the configuration names one: without it, a month carries no
//! friction counts, and a key alone never turns it on.
use crate::AppError;
use serde::{Deserialize, Serialize};

/// Candidate prompts one month may send when the file does not say.
pub const DEFAULT_MAX_PROMPTS_PER_MONTH: u32 = 6_000;
/// The most a month may send: the runtime hands over no more candidates.
pub const MAX_PROMPTS_PER_MONTH: u32 = 12_000;

/// The services Mash can ask; each has its own address and request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecisionService {
    /// `TypeSafe`'s decision models (`https://api.typesafe.ai`).
    Typesafe,
}

/// `[decisions]`: who judges whether a prompt pushes back on the agent.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Decisions {
    pub service: DecisionService,
    /// The decision model's name as that service knows it.
    pub model: String,
    /// The environment variable that holds the API key.
    pub token_env: String,
    /// Candidate prompts one month may send; a month with more is not scored.
    #[serde(default = "default_max", skip_serializing_if = "is_default_max")]
    pub max_prompts_per_month: u32,
}

const fn default_max() -> u32 {
    DEFAULT_MAX_PROMPTS_PER_MONTH
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde skip predicates receive references"
)]
const fn is_default_max(value: &u32) -> bool {
    *value == DEFAULT_MAX_PROMPTS_PER_MONTH
}

impl Decisions {
    pub fn validate(&self) -> Result<(), AppError> {
        super::embeddings::validate_service(self.endpoint(), &self.token_env, "decisions")?;
        if self.model.trim().is_empty()
            || self.model.len() > 200
            || self.model.chars().any(char::is_control)
        {
            return Err(AppError::configuration(
                "decisions model must be a name of at most 200 characters",
            ));
        }
        if !(1..=MAX_PROMPTS_PER_MONTH).contains(&self.max_prompts_per_month) {
            return Err(AppError::configuration(format!(
                "decisions max_prompts_per_month must be from 1 to {MAX_PROMPTS_PER_MONTH}"
            )));
        }
        Ok(())
    }

    /// Where a decision is asked for.
    pub const fn endpoint(&self) -> &'static str {
        match self.service {
            DecisionService::Typesafe => "https://api.typesafe.ai/v1/systemone",
        }
    }

    /// The API key: the variable `token_env` names, or the copy saved for it
    /// under Mash's own directory.
    pub fn token(&self) -> Option<String> {
        super::secret(&self.token_env)
    }
}

#[cfg(test)]
mod tests {
    use super::super::document::parse_document;

    const BASE: &str = "version = 1\nproviders = {}\n";

    #[test]
    fn the_table_is_strict_optional_and_bounded() {
        let without = parse_document(BASE.as_bytes()).unwrap();
        assert!(without.decisions.is_none());
        let with = format!(
            "{BASE}[decisions]\nservice = 'typesafe'\nmodel = 'jev-latest'\ntoken_env = 'TYPESAFE_API_KEY'\n"
        );
        let decisions = parse_document(with.as_bytes()).unwrap().decisions.unwrap();
        assert_eq!(decisions.model, "jev-latest");
        assert_eq!(decisions.max_prompts_per_month, 6_000);
        assert_eq!(decisions.endpoint(), "https://api.typesafe.ai/v1/systemone");
        let bounded = format!("{with}max_prompts_per_month = 200\n");
        let parsed = parse_document(bounded.as_bytes()).unwrap();
        assert_eq!(parsed.decisions.unwrap().max_prompts_per_month, 200);
        for refused in [
            format!("{with}max_prompts_per_month = 0\n"),
            format!("{with}max_prompts_per_month = 12001\n"),
            format!("{with}api_key = 'secret'\n"),
            with.replace("'typesafe'", "'other'"),
            with.replace("'jev-latest'", "' '"),
            with.replace("'TYPESAFE_API_KEY'", "'not a name'"),
            format!("{BASE}[decisions]\nservice = 'typesafe'\nmodel = 'jev-latest'\n"),
        ] {
            assert!(parse_document(refused.as_bytes()).is_err(), "{refused}");
        }
    }
}
