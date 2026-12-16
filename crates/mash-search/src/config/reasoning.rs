//! How much a model may reason before it replies, as a configuration table
//! sets it: an effort level or a budget of reasoning tokens, never both.
//! `OpenRouter` takes either as its `reasoning` parameter (`{"effort": ...}`
//! or `{"max_tokens": N}`); it does not read a top-level
//! `reasoning_effort`. Other OpenAI-compatible services take only
//! `reasoning_effort`, so a budget is not sent to them: there it bounds only
//! the reply allowance, which holds reasoning and reply together.
use super::ReasoningEffort;
use crate::AppError;
use serde_json::{Map, Value, json};

/// The fewest and most reasoning tokens a budget may name: providers'
/// smallest budget (Anthropic's 1,024) and a ceiling well past any reply.
pub const REASONING_TOKENS: std::ops::RangeInclusive<u32> = 1_024..=32_000;

/// What a request asks of the model's reasoning.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reasoning {
    pub effort: Option<ReasoningEffort>,
    pub max_tokens: Option<u32>,
}

impl Reasoning {
    /// A table's `reasoning_effort` and `max_reasoning_tokens`, refused when
    /// both are set or the budget is out of range.
    pub fn configured(
        effort: Option<ReasoningEffort>,
        max_tokens: Option<u32>,
        table: &str,
    ) -> Result<Self, AppError> {
        if effort.is_some() && max_tokens.is_some() {
            return Err(AppError::configuration(format!(
                "{table} sets reasoning_effort or max_reasoning_tokens, not both"
            )));
        }
        if max_tokens.is_some_and(|tokens| !REASONING_TOKENS.contains(&tokens)) {
            return Err(AppError::configuration(format!(
                "{table} max_reasoning_tokens must be between {} and {}",
                REASONING_TOKENS.start(),
                REASONING_TOKENS.end()
            )));
        }
        Ok(Self { effort, max_tokens })
    }

    /// The request's fields for it: `OpenRouter`'s `reasoning` object with
    /// the budget, else the effort; for another service `reasoning_effort`
    /// alone. Nothing when neither is set.
    pub fn fields(self, openrouter: bool) -> Map<String, Value> {
        let mut fields = Map::new();
        let effort = self
            .effort
            .and_then(|effort| serde_json::to_value(effort).ok());
        if openrouter {
            let reasoning = match (self.max_tokens, effort) {
                (Some(tokens), _) => Some(json!({"max_tokens": tokens})),
                (None, Some(effort)) => Some(json!({"effort": effort})),
                (None, None) => None,
            };
            if let Some(reasoning) = reasoning {
                fields.insert("reasoning".to_owned(), reasoning);
            }
        } else if let Some(effort) = effort {
            fields.insert("reasoning_effort".to_owned(), effort);
        }
        fields
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openrouter_gets_its_reasoning_object_and_others_only_an_effort() {
        let budget = Reasoning {
            effort: None,
            max_tokens: Some(2_000),
        };
        assert_eq!(
            Value::Object(budget.fields(true)),
            json!({"reasoning": {"max_tokens": 2_000}})
        );
        assert!(budget.fields(false).is_empty());
        let low = Reasoning {
            effort: Some(ReasoningEffort::Low),
            max_tokens: None,
        };
        assert_eq!(
            Value::Object(low.fields(true)),
            json!({"reasoning": {"effort": "low"}})
        );
        assert_eq!(
            Value::Object(low.fields(false)),
            json!({"reasoning_effort": "low"})
        );
        assert!(Reasoning::default().fields(true).is_empty());
        // Reasoning off is OpenRouter's effort "none".
        let off = Reasoning {
            effort: Some(ReasoningEffort::None),
            max_tokens: None,
        };
        assert_eq!(
            Value::Object(off.fields(true)),
            json!({"reasoning": {"effort": "none"}})
        );
        assert!(Reasoning::configured(Some(ReasoningEffort::Low), Some(2_000), "t").is_err());
        assert!(Reasoning::configured(None, Some(100), "t").is_err());
        assert!(Reasoning::configured(None, Some(64_000), "t").is_err());
        assert_eq!(
            Reasoning::configured(None, Some(2_000), "t").unwrap(),
            budget
        );
    }
}
