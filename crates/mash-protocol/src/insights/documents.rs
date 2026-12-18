//! Full report definitions and prepared calendar identity shared by clients and service.
use super::{reflection, reports};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod scope;
mod sections;
pub use scope::{DateRange, Scope};
pub use sections::{QuestionPeriod, ReportSection, ReportSectionKind, ReportSectionWidth};

pub(super) const fn enabled() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "DocumentAction")]
pub enum Action {
    #[serde(deserialize_with = "list")]
    List,
    Get {
        id: String,
    },
    Prepare {
        id: String,
        expected_revision: u64,
    },
    Month {
        preset: MonthPreset,
    },
    Save {
        definition: Box<Definition>,
        id: Option<String>,
        expected_revision: Option<u64>,
    },
    Delete {
        id: String,
        expected_revision: u64,
    },
    Duplicate {
        id: String,
        expected_revision: u64,
        name: String,
    },
}

fn list<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<(), D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}
    Empty::deserialize(decoder).map(|_| ())
}

impl Action {
    pub fn writes(&self) -> bool {
        !matches!(
            self,
            Self::List | Self::Get { .. } | Self::Prepare { .. } | Self::Month { .. }
        )
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "DocumentDefinition")]
pub struct Definition {
    pub name: String,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub period: DateRange,
    pub time_zone: String,
    #[serde(default = "month_sections")]
    pub sections: Vec<ReportSection>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SavedDocument {
    #[serde(default = "format_version")]
    pub format_version: u32,
    pub id: String,
    pub revision: u64,
    pub created_at: String,
    pub updated_at: String,
    pub definition: Definition,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Documents {
    #[serde(default)]
    pub reports: Vec<SavedDocument>,
    pub prepared: Option<PreparedDocument>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreparedDocument {
    pub report: SavedDocument,
    pub period: reflection::Period,
    pub scope_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<MonthPreset>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportMonthPreset")]
pub struct MonthPreset {
    pub month: String,
    pub time_zone: String,
}

const fn format_version() -> u32 {
    1
}

pub fn month_sections() -> Vec<ReportSection> {
    use ReportSectionKind as K;
    [
        ("summary", K::Summary),
        ("numbers", K::Numbers),
        ("topics", K::Topics),
        ("chat_map", K::ChatMap),
        ("priorities", K::Priorities),
        ("observations", K::Observations),
        ("projects", K::Projects),
        ("memories", K::Memories),
        ("leaned_on", K::LeanedOn),
        ("friction", K::Friction),
        ("automations", K::Automations),
        ("questions", K::Questions),
        ("time_pattern", K::TimePattern),
        ("activity", K::Activity),
    ]
    .into_iter()
    .map(|(id, kind)| ReportSection::Builtin {
        id: id.into(),
        kind,
        enabled: true,
        width: ReportSectionWidth::Normal,
    })
    .collect()
}
