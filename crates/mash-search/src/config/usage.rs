//! `[usage]`: how long this computer's usage log keeps a call. The log keeps
//! 90 days unless the configuration says otherwise.
use crate::AppError;
use serde::{Deserialize, Serialize};

/// How long the usage log keeps a call unless configured otherwise.
pub const DEFAULT_USAGE_RETENTION_DAYS: u32 = 90;
/// The longest retention a configuration may choose: ten years.
const MAX_RETENTION_DAYS: u32 = 3650;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Usage {
    /// Delete calls older than this many days.
    pub retention_days: u32,
    /// Deliver new client diagnostics to the configured Mash server.
    pub upload_diagnostics: bool,
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            retention_days: DEFAULT_USAGE_RETENTION_DAYS,
            upload_diagnostics: true,
        }
    }
}

impl Usage {
    pub fn validate(self) -> Result<(), AppError> {
        if (1..=MAX_RETENTION_DAYS).contains(&self.retention_days) {
            Ok(())
        } else {
            Err(AppError::configuration(format!(
                "usage retention_days must be between 1 and {MAX_RETENTION_DAYS}"
            )))
        }
    }

    /// The retention in milliseconds.
    #[must_use]
    pub fn retention_ms(self) -> i64 {
        i64::from(self.retention_days) * 24 * 60 * 60 * 1000
    }

    /// Serde skip predicate: a file that does not set the table keeps not
    /// setting it when Mash rewrites it.
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "Serde skip predicates receive references"
    )]
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::Usage;

    #[test]
    fn the_usage_log_keeps_ninety_days_unless_configured() {
        assert_eq!(toml::from_str::<Usage>("").unwrap().retention_days, 90);
        let configured: Usage = toml::from_str("retention_days = 7").unwrap();
        assert_eq!(configured.retention_ms(), 7 * 86_400_000);
        assert!(toml::from_str::<Usage>("keep = 3").is_err());
        for days in [0, 3651] {
            assert!(
                Usage {
                    retention_days: days,
                    ..Usage::default()
                }
                .validate()
                .is_err(),
                "{days}"
            );
        }
        assert!(Usage::default().validate().is_ok());
    }

    #[test]
    fn the_node_configuration_reads_and_checks_its_usage_table() {
        let parse = |text: &str| super::super::document::parse_document(text.as_bytes());
        let base = "version = 1\nproviders = {}\n";
        assert_eq!(parse(base).unwrap().usage, Usage::default());
        let configured = parse(&format!("{base}[usage]\nretention_days = 30\n")).unwrap();
        assert_eq!(configured.usage.retention_days, 30);
        assert!(configured.usage.upload_diagnostics);
        let opted_out = parse(&format!("{base}[usage]\nupload_diagnostics = false\n")).unwrap();
        assert!(!opted_out.usage.upload_diagnostics);
        assert!(parse(&format!("{base}[usage]\nretention_days = 0\n")).is_err());
        assert!(parse(&format!("{base}[usage]\nrecord = false\n")).is_err());
    }
}
