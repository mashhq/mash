//! Service-owned report writing names an existing scope without supplying evidence.
use super::documents::MonthPreset;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportWritingSection")]
pub struct SectionTarget {
    pub id: String,
    pub expected_revision: u64,
    pub expected_scope_key: String,
    pub section_id: String,
    pub preset: Option<MonthPreset>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "ReportWritingAction")]
pub enum Action {
    StartSection {
        target: SectionTarget,
        attempt: String,
        consent: bool,
        #[serde(default)]
        require_decisions: bool,
    },
    SectionStatus {
        target: SectionTarget,
    },
    StartMonth {
        preset: MonthPreset,
        #[serde(default)]
        require_decisions: bool,
    },
    MonthStatus {
        preset: MonthPreset,
    },
}
