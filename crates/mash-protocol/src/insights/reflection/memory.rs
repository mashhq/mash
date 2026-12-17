//! Reflection memory rows and measured facts; no reads or configuration.
use mash_model::topic_icon::TopicIcon;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One message a record cites, with the words it quotes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecordEvidence {
    pub chat_id: String,
    pub message_id: String,
    pub quote: String,
}

/// A record at its current revision, as the service's memory views read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryRow {
    pub source_id: String,
    pub node: String,
    pub id: String,
    pub revision: i64,
    pub kind: String,
    pub body: String,
    pub state: Option<String>,
    pub review: Option<String>,
    pub project: Option<String>,
    pub project_key: Option<String>,
    pub project_name: Option<String>,
    pub agent: Option<String>,
    /// Milliseconds since the epoch.
    pub first_saved_at: i64,
    pub ended_at: Option<i64>,
    pub evidence: Option<RecordEvidence>,
}

/// A supersession made in the period: `record_id` replaced `target_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryLink {
    pub source_id: String,
    pub record_id: String,
    pub target_id: String,
    pub linked_at: i64,
}

/// A record agents asked for in the period, with how often and by whom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryRead {
    pub record: MemoryRow,
    pub asked: i64,
    /// The asking agents' names, as the usage log has them.
    pub agents: Vec<String>,
}

/// What the service read of the period's memory, sent with the reflection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MemoryRows {
    pub records: Vec<MemoryRow>,
    pub links: Vec<MemoryLink>,
    /// The records asked for most in the period, most first; absent when the
    /// service has no read signal to count them from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reads: Option<Vec<MemoryRead>>,
}

/// Memory saved and changed in the period; every item cites its record.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryFacts {
    pub kind: MemoryKind,
    /// Records first saved in the period, and how many of them still stand.
    pub saved: u64,
    pub standing: u64,
    /// Those records by project, most first, each with one of them.
    pub settled: Vec<SettledProject>,
    /// Records the period replaced, newest first, of `changes` in all.
    pub changed_mind: Vec<ChangedMind>,
    pub changes: u64,
    /// Records withdrawn in the period, newest first, of `endings` in all.
    pub ended: Vec<EndedRecord>,
    pub endings: u64,
    /// The records agents asked for most in the period, most first, at most
    /// three; null when the service's usage log could not be read.
    #[serde(default)]
    pub leaned_on: Option<Vec<LeanedOn>>,
}

/// A record agents asked for in the period: how often, and which agents.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LeanedOn {
    pub record: CitedRecord,
    pub asked: u64,
    pub agents: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    ReflectionMemory,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SettledProject {
    /// Null for records saved for no project.
    pub name: Option<String>,
    pub records: u64,
    pub example: CitedRecord,
}

/// A record the period replaced, and the one that replaced it.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangedMind {
    pub was: CitedRecord,
    pub now: CitedRecord,
    pub changed_at: String,
}

/// A record withdrawn in the period with nothing in its place.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EndedRecord {
    pub record: CitedRecord,
    pub ended_at: String,
}

/// A record shown as a fact: its statement, and what it cites.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CitedRecord {
    pub source_id: String,
    /// The machine that saved it.
    pub node: String,
    pub record_id: String,
    /// `decision`, `preference` or `note`.
    pub kind: String,
    pub statement: String,
    pub truncated: bool,
    pub project: Option<String>,
    pub agent: Option<String>,
    pub saved_at: String,
    /// Null when the record's evidence no longer holds.
    pub evidence: Option<CitedMessage>,
    /// The topic icon the dashboard draws it with: the nearest of the list to
    /// its statement. The Insights runtime sends none.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
}

/// A message a record rests on: where to open it, and its quoted words.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CitedMessage {
    pub source_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub quote: String,
}
