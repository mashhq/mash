//! This machine's bounded diagnosis of its last custom inbox scan.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub exporter: String,
    /// Unix seconds at completion of this scan, not proof of newer source coverage.
    pub checked_at: i64,
    pub files: u64,
    pub rejected: u64,
    pub problems: Vec<Problem>,
    pub omitted_problems: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    /// A filename inside this exporter's inbox, never source text or a full path.
    pub file: String,
    pub reason: String,
}
