//! Durable interpretation and completeness contract for rebuilding derived views.
use crate::provider::Provider;
use serde::{Deserialize, Serialize};

/// The part of every agent's interpretation version that all agents share.
/// Raise it only when a change alters how every agent's history is read
/// (canonical enrichment, the message model): every source of every agent
/// is then read again. A change to one agent's adapter raises that agent's
/// own part in [`adapter_interpretation`] instead.
pub const SHARED_INTERPRETATION: u32 = 9;

/// The interpretation version of `provider`'s sources: the shared part plus
/// the agent's own. Source stamps, scans, checkpoints, delta bases, parse
/// caches and the service's contributions carry it, and a source read under
/// any other version is read again. Each part only ever rises, so an agent's
/// version rises with either and never repeats an earlier one.
pub const fn interpretation_version(provider: Provider) -> u32 {
    SHARED_INTERPRETATION + adapter_interpretation(provider)
}

/// Each agent's own part. Raise one when its adapter reads its history
/// differently, so only that agent's sources are read again. Every agent was
/// at version 9 when versions became per agent, so each started at 0.
const fn adapter_interpretation(provider: Provider) -> u32 {
    match provider {
        Provider::ClaudeCode
        | Provider::Codex
        | Provider::Opencode
        | Provider::Copilot
        | Provider::Cursor
        | Provider::Grok
        | Provider::Antigravity
        | Provider::Custom => 0,
    }
}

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

    /// A finished scan can certify views of retained history even when a source
    /// was rejected. This says nothing about coverage of the provider history.
    /// A machine's certificate carries the shared part: its sources' own
    /// versions are checked when its coverage is reported.
    pub fn permits_views(&self) -> bool {
        self.interpretation_version == SHARED_INTERPRETATION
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
            SHARED_INTERPRETATION - 1,
            SHARED_INTERPRETATION,
            SHARED_INTERPRETATION + 1,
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
                let expected = version == SHARED_INTERPRETATION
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
