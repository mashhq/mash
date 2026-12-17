//! Scoped reflection requests stay in the application.
use super::{Period, Pushback};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A period's facts scored by a decision service, to read and keep.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scored {
    #[serde(default)]
    pub nodes: Option<Vec<String>>,
    #[serde(default)]
    pub scope: Option<super::super::documents::Scope>,
    pub period: Period,
    pub pushback: Pushback,
}

/// Ask for a period's candidate prompts, at most `limit` of them.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Prompts {
    #[serde(default)]
    pub nodes: Option<Vec<String>>,
    #[serde(default)]
    pub scope: Option<super::super::documents::Scope>,
    #[serde(default)]
    pub expected_source_revision: Option<String>,
    pub period: Period,
    pub limit: u32,
    /// The scorer about to judge them: candidates whose kept score by it
    /// still stands are left out. Omit for every candidate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scorer: Option<String>,
}
