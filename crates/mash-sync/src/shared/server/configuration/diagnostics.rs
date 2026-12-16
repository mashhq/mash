//! The `[diagnostics]` settings: what the service records about its own
//! database work to diagnose it. Off unless configured.
use serde::Deserialize;

use crate::AppError;

/// The shortest threshold a configuration may choose: below it the log
/// would grow with ordinary questions.
const MIN_EXPLAIN_MS: u32 = 100;
/// The longest an analytical query may run.
const MAX_EXPLAIN_MS: u32 = 120_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Diagnostics {
    /// Log the plan of each analytical query that takes longer than this
    /// many milliseconds in PostgreSQL's own log (`auto_explain`), without
    /// its parameters. The log keeps the query's text, which is history.
    pub explain_analytics_over_ms: Option<u32>,
}

impl Diagnostics {
    pub(super) fn validate(self) -> Result<(), AppError> {
        match self.explain_analytics_over_ms {
            Some(ms) if !(MIN_EXPLAIN_MS..=MAX_EXPLAIN_MS).contains(&ms) => {
                Err(AppError::configuration(format!(
                    "diagnostics.explain_analytics_over_ms must be between {MIN_EXPLAIN_MS} and {MAX_EXPLAIN_MS}"
                )))
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Diagnostics;

    #[test]
    fn plans_are_explained_only_when_configured_within_bounds() {
        assert_eq!(
            toml::from_str::<Diagnostics>("").unwrap(),
            Diagnostics::default()
        );
        let configured: Diagnostics = toml::from_str("explain_analytics_over_ms = 5000").unwrap();
        assert_eq!(configured.explain_analytics_over_ms, Some(5000));
        assert!(configured.validate().is_ok());
        assert!(toml::from_str::<Diagnostics>("statements = true").is_err());
        for ms in [99, 120_001] {
            let diagnostics = Diagnostics {
                explain_analytics_over_ms: Some(ms),
            };
            assert!(diagnostics.validate().is_err(), "{ms}");
        }
    }
}
