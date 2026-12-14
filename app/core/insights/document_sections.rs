//! Independent written sections, using the reflection's evidence vocabulary.
use super::{documents, reflection, runtime, types::ProcessRequest};
use crate::{AppError, analytics, config::ResolvedConfig, records::TopicIcon};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "ReportSectionDraft")]
pub enum Draft {
    Summary {
        headline: String,
        summary: String,
    },
    Topics {
        topics: Vec<reflection::Topic>,
    },
    Priorities {
        areas: Vec<reflection::AreaTag>,
    },
    Observations {
        observations: Vec<reflection::Observation>,
    },
    Projects {
        projects: Vec<reflection::ProjectHabits>,
    },
    Friction {
        frictions: Vec<reflection::Friction>,
    },
    Automations {
        automations: Vec<reflection::Automation>,
    },
    Questions {
        questions: Vec<reflection::Question>,
    },
    TimePattern {
        time_pattern: Option<String>,
        time_pattern_icon: Option<TopicIcon>,
    },
}

impl Draft {
    pub fn kind(&self) -> documents::ReportSectionKind {
        use documents::ReportSectionKind as Kind;
        match self {
            Self::Summary { .. } => Kind::Summary,
            Self::Topics { .. } => Kind::Topics,
            Self::Priorities { .. } => Kind::Priorities,
            Self::Observations { .. } => Kind::Observations,
            Self::Projects { .. } => Kind::Projects,
            Self::Friction { .. } => Kind::Friction,
            Self::Automations { .. } => Kind::Automations,
            Self::Questions { .. } => Kind::Questions,
            Self::TimePattern { .. } => Kind::TimePattern,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportSectionProvenance")]
pub struct Provenance {
    pub period: reflection::Period,
    pub source_revision: String,
    pub generated_by: reflection::Generator,
    pub generated_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportSectionRecordRef")]
pub struct RecordRef {
    pub source_id: String,
    pub record_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SavedReportSection")]
pub struct Saved {
    pub format_version: u32,
    pub scope_key: String,
    pub provenance: Provenance,
    pub content: Draft,
    pub history_fingerprint: String,
    pub chats: Vec<reflection::ChatRef>,
    pub records: Vec<RecordRef>,
    pub memory_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ReportSectionState")]
pub enum State {
    Current,
    Stale,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportSectionResult")]
pub struct SectionResult {
    pub state: State,
    pub saved: Saved,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportSectionRead")]
pub struct SectionRead {
    pub id: String,
    pub kind: documents::ReportSectionKind,
    pub result: Option<SectionResult>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "DocumentRead")]
pub struct Page {
    pub context: reflection::Context,
    pub memory_fingerprint: Option<String>,
    pub sections: Vec<SectionRead>,
}

#[derive(Debug, Clone, Serialize)]
pub(super) struct Input {
    pub definition: documents::Definition,
    pub period: reflection::Period,
    pub dataset: analytics::Dataset,
    pub memory: Option<reflection::MemoryRows>,
    pub interruptions: Option<Vec<reflection::InterruptedChat>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Write {
    pub prepared: documents::PreparedDocument,
    pub draft: Draft,
    pub model: String,
    pub expected_history_fingerprint: String,
    pub expected_source_revision: String,
    pub expected_memory_fingerprint: Option<String>,
}

pub(super) async fn read(
    configuration: &ResolvedConfig,
    prepared: documents::PreparedDocument,
) -> Result<Page, AppError> {
    let input = reflection::report_input(configuration, &prepared).await?;
    runtime::invoke(
        configuration,
        ProcessRequest::DocumentRead { input },
        120_000,
    )
    .await
}

pub(super) async fn write(
    configuration: &ResolvedConfig,
    request: Write,
) -> Result<SectionResult, AppError> {
    let input = reflection::report_input(configuration, &request.prepared).await?;
    runtime::invoke(
        configuration,
        ProcessRequest::DocumentSection {
            input,
            kind: request.draft.kind(),
            draft: request.draft,
            model: request.model,
            expected_history_fingerprint: request.expected_history_fingerprint,
            expected_source_revision: request.expected_source_revision,
            expected_memory_fingerprint: request.expected_memory_fingerprint,
        },
        120_000,
    )
    .await
}
