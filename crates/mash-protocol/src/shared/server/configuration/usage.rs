//! The `[usage]` settings: whether the server keeps its usage log, and for
//! how long. The log is on unless a configuration turns it off, and keeps 90
//! days.
use serde::Deserialize;

use crate::AppError;

/// How long the usage log keeps an event unless configured otherwise.
pub const DEFAULT_RETENTION_DAYS: u32 = 90;
/// The longest retention a configuration may choose: ten years.
const MAX_RETENTION_DAYS: u32 = 3650;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Usage {
    /// Record each history read the server answers.
    pub record: bool,
    /// Delete events older than this many days.
    pub retention_days: u32,
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            record: true,
            retention_days: DEFAULT_RETENTION_DAYS,
        }
    }
}

impl Usage {
    pub(super) fn validate(self) -> Result<(), AppError> {
        if (1..=MAX_RETENTION_DAYS).contains(&self.retention_days) {
            Ok(())
        } else {
            Err(AppError::configuration(format!(
                "usage.retention_days must be between 1 and {MAX_RETENTION_DAYS}"
            )))
        }
    }

    /// The retention in milliseconds.
    #[must_use]
    pub fn retention_ms(self) -> i64 {
        i64::from(self.retention_days) * 24 * 60 * 60 * 1000
    }
}

#[cfg(test)]
mod tests {
    use super::Usage;

    #[test]
    fn the_usage_log_records_and_keeps_ninety_days_unless_configured() {
        assert_eq!(
            toml::from_str::<Usage>("").unwrap(),
            Usage {
                record: true,
                retention_days: 90
            }
        );
        let configured: Usage = toml::from_str("record = false\nretention_days = 7").unwrap();
        assert!(!configured.record);
        assert_eq!(configured.retention_ms(), 7 * 86_400_000);
        assert!(toml::from_str::<Usage>("keep = 3").is_err());
        for days in [0, 3651] {
            let usage = Usage {
                retention_days: days,
                ..Usage::default()
            };
            assert!(usage.validate().is_err(), "{days}");
        }
        assert!(Usage::default().validate().is_ok());
    }
}
