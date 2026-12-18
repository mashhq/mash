//! The home time zone Insights uses for months, days and hours.
use serde::{Deserialize, Serialize};

use crate::AppError;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Analytics {
    /// The IANA time zone Insights counts months, days and hours in, such as
    /// `Asia/Ho_Chi_Minh`, whichever device reads them. Unset, this
    /// machine's own zone is used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
}

/// The time zone Insights counts in, and where it comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct HomeTimeZone {
    /// An IANA time zone name.
    pub time_zone: String,
    pub source: HomeTimeZoneSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HomeTimeZoneSource {
    /// `[analytics] time_zone` in the configuration file.
    Configured,
    /// Not configured: the zone this machine is set to.
    Machine,
    /// Not configured, and this machine's zone could not be told: UTC.
    Fallback,
}

impl HomeTimeZone {
    /// `configured`, else this machine's zone, else UTC.
    pub fn resolve(configured: Option<&str>) -> Self {
        resolve(configured, crate::platform::time_zone::machine_time_zone)
    }
}

fn resolve(configured: Option<&str>, machine: impl FnOnce() -> Option<String>) -> HomeTimeZone {
    if let Some(name) = configured {
        return HomeTimeZone {
            time_zone: name.to_owned(),
            source: HomeTimeZoneSource::Configured,
        };
    }
    machine().map_or_else(
        || HomeTimeZone {
            time_zone: "UTC".to_owned(),
            source: HomeTimeZoneSource::Fallback,
        },
        |name| HomeTimeZone {
            time_zone: name,
            source: HomeTimeZoneSource::Machine,
        },
    )
}

impl Analytics {
    /// The time zone Insights counts in: the configured one, else this
    /// machine's, else UTC.
    pub fn home_time_zone(&self) -> HomeTimeZone {
        HomeTimeZone::resolve(self.time_zone.as_deref())
    }

    pub(super) fn validate(&self) -> Result<(), AppError> {
        if let Some(name) = &self.time_zone {
            validate_time_zone(name)?;
        }
        Ok(())
    }
}

/// An error unless `name` is an IANA time zone name Mash knows.
pub(super) fn validate_time_zone(name: &str) -> Result<(), AppError> {
    if crate::platform::time_zone::is_time_zone(name) {
        Ok(())
    } else {
        Err(AppError::configuration(format!(
            "analytics time_zone must be an IANA time zone name such as \"Europe/Berlin\" or \"UTC\", not {name:?}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::document::parse_document;

    #[test]
    fn analytics_configuration_has_no_default_override() {
        let parsed = parse_document(b"version = 1\n[providers]\n").unwrap();
        assert_eq!(parsed.analytics, Analytics::default());
        assert_eq!(serde_json::to_string(&parsed.analytics).unwrap(), "{}");
    }

    #[test]
    fn analytics_configuration_refuses_retired_executables() {
        let config = "version = 1\n[providers]\n[analytics]\nexecutable = 'mash-insights'\n";
        assert!(parse_document(config.as_bytes()).is_err());
    }

    #[test]
    fn the_home_time_zone_is_an_iana_name() {
        let config = "version = 1\n[providers]\n[analytics]\ntime_zone = 'Asia/Ho_Chi_Minh'\n";
        let parsed = parse_document(config.as_bytes()).unwrap().analytics;
        assert_eq!(parsed.time_zone.as_deref(), Some("Asia/Ho_Chi_Minh"));
        assert_eq!(
            parsed.home_time_zone(),
            HomeTimeZone {
                time_zone: "Asia/Ho_Chi_Minh".to_owned(),
                source: HomeTimeZoneSource::Configured,
            }
        );
        for zone in ["''", "'Asia/Atlantis'", "'+07:00'", "'europe/berlin'", "7"] {
            let config = format!("version = 1\n[providers]\n[analytics]\ntime_zone = {zone}\n");
            assert!(parse_document(config.as_bytes()).is_err(), "{zone}");
        }
    }

    #[test]
    fn without_a_home_time_zone_the_machines_is_used_then_utc() {
        assert_eq!(
            resolve(None, || Some("Europe/Berlin".to_owned())),
            HomeTimeZone {
                time_zone: "Europe/Berlin".to_owned(),
                source: HomeTimeZoneSource::Machine,
            }
        );
        assert_eq!(
            resolve(None, || None),
            HomeTimeZone {
                time_zone: "UTC".to_owned(),
                source: HomeTimeZoneSource::Fallback,
            }
        );
        assert_eq!(
            resolve(Some("UTC"), || panic!("not asked")).source,
            HomeTimeZoneSource::Configured
        );
    }
}
