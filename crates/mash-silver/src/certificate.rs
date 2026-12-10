//! Durable interpretation and completeness contract for rebuilding derived views.
use serde::{Deserialize, Serialize};

/// Increment when native interpretation or canonical enrichment rules change.
/// A checkpoint produced by another version cannot skip provider replay.
pub const INTERPRETATION_VERSION: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Completeness {
    Unverified,
    Pending,
    Incomplete,
    Complete,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Certificate {
    pub revision: u64,
    pub interpretation_version: u32,
    pub completeness: Completeness,
    pub rejected_sources: u64,
}

impl Certificate {
    pub fn is_complete(&self) -> bool {
        self.completeness == Completeness::Complete
    }

    /// A finished scan can certify views of retained silver even when a source
    /// was rejected. This says nothing about coverage of the provider history.
    pub fn permits_views(&self) -> bool {
        self.interpretation_version == INTERPRETATION_VERSION
            && matches!(
                self.completeness,
                Completeness::Complete | Completeness::Incomplete
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_view_eligibility_requires_current_interpretation_and_finished_scan() {
        for version in [
            0,
            INTERPRETATION_VERSION - 1,
            INTERPRETATION_VERSION,
            INTERPRETATION_VERSION + 1,
        ] {
            for completeness in [
                Completeness::Unverified,
                Completeness::Pending,
                Completeness::Incomplete,
                Completeness::Complete,
            ] {
                let certificate = Certificate {
                    revision: 0,
                    interpretation_version: version,
                    completeness,
                    rejected_sources: u64::from(completeness == Completeness::Incomplete),
                };
                let expected = version == INTERPRETATION_VERSION
                    && [Completeness::Incomplete, Completeness::Complete].contains(&completeness);
                assert_eq!(certificate.permits_views(), expected);
                assert_eq!(
                    certificate.is_complete(),
                    completeness == Completeness::Complete
                );
            }
        }
    }
}
