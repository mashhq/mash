//! Portable analysis requests, selections and their historical defaults.
use super::{Controls, TimelineOptions};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    #[default]
    Auto,
    Cpu,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    pub request: Options,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnitRef {
    pub source_id: String,
    pub chat_id: String,
    pub turn_id: Option<String>,
    /// Set when the unit is a saved memory rather than a chat: the memory's
    /// id. `chat_id` then holds the memory's id as well, so identity joins
    /// keep working; `memory_id` is the label that says what the unit is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub chats: Option<Vec<ChatRef>>,
    pub turns: Option<Vec<TurnRef>>,
    pub start: Option<String>,
    pub end: Option<String>,
    pub projects: Option<Vec<String>>,
    pub agents: Option<Vec<crate::provider::Provider>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exporters: Option<Vec<String>>,
    pub sources: Option<Vec<String>>,
    #[serde(default)]
    pub exclude_subagents: bool,
    /// Retired annotation filters: accepted so selections saved before
    /// the annotation removal still decode. They select nothing now and
    /// are never written back.
    #[serde(default, rename = "topics", skip_serializing)]
    #[schemars(skip)]
    pub removed_topics: Option<serde::de::IgnoredAny>,
    #[serde(default, rename = "subjects", skip_serializing)]
    #[schemars(skip)]
    pub removed_subjects: Option<serde::de::IgnoredAny>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatRef {
    pub source_id: String,
    pub chat_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TurnRef {
    pub source_id: String,
    pub chat_id: String,
    pub turn_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Preview,
    Prepare,
    Topics,
    Clusters,
    /// The period's reflection: Mash's facts and its saved writeup, if any.
    Reflection,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    #[default]
    Chat,
    Turn,
}
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Text {
    #[default]
    User,
    Dialogue,
}

/// Which documents an analysis reads. Chats are the historical default.
/// A saved memory is a whole-document unit of its own (see
/// `Options::inputs`): one memory, one unit, weighted exactly like a chat
/// unit. A memory and a chat it cites as evidence are independent
/// documents — selecting both counts both, and the coverage reports how
/// many selected memories cite a selected chat rather than hiding the
/// overlap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Inputs {
    #[default]
    Chats,
    Memories,
    Both,
}

impl Inputs {
    /// Whether this is the default (chats only).
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Chats)
    }

    /// Whether chat units are read.
    pub fn includes_chats(self) -> bool {
        matches!(self, Self::Chats | Self::Both)
    }

    /// Whether saved-memory units are read.
    pub fn includes_memories(self) -> bool {
        matches!(self, Self::Memories | Self::Both)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub max_units: u32,
    pub max_text_bytes: u32,
    pub timeout_ms: u32,
    pub max_response_bytes: u32,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_units: 10_000,
            max_text_bytes: 8_000_000,
            timeout_ms: 120_000,
            max_response_bytes: 1_000_000,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Automatic {
    #[default]
    Auto,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum GroupCount {
    Fixed(u32),
    Automatic(Automatic),
}
impl Default for GroupCount {
    fn default() -> Self {
        Self::Automatic(Automatic::Auto)
    }
}
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Recipe {
    #[default]
    Configured,
}
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Embeddings {
    pub recipe: Recipe,
    pub device: Device,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub action: Action,
    #[serde(default)]
    pub unit: Unit,
    #[serde(default)]
    pub text: Text,
    /// Which documents are read: chats, saved memories, or both. Memories
    /// are whole-document units under either `unit` setting, and their text
    /// is the memory body as authored — the dialogue cleaning controls do
    /// not apply to them.
    /// The default stays off the wire so legacy requests round-trip exactly.
    #[serde(default, skip_serializing_if = "Inputs::is_default")]
    pub inputs: Inputs,
    #[serde(default)]
    pub selection: Selection,
    pub sample_size: Option<u32>,
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default = "topic_count")]
    pub topic_count: GroupCount,
    #[serde(default)]
    pub group_count: GroupCount,
    #[serde(default)]
    pub embeddings: Embeddings,
    #[serde(default)]
    pub controls: Controls,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<TimelineOptions>,
    /// The IANA zone days are counted in, normally the node's home zone
    /// (`[analytics] time_zone`): a reflection's local days, and for Themes
    /// the days a theme is supported on and the project timeline's day, week
    /// and month bins. Required for reflections; elsewhere absent means UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
}
const fn topic_count() -> GroupCount {
    GroupCount::Fixed(8)
}

impl Action {
    /// Whether this action is a reflection, answered by its own runtime operation.
    pub const fn reflects(self) -> bool {
        matches!(self, Self::Reflection)
    }
}

impl Options {
    /// A reflection with every other setting at its default; set the period.
    pub fn reflection() -> Self {
        Self {
            action: Action::Reflection,
            unit: Unit::default(),
            text: Text::default(),
            inputs: Inputs::default(),
            selection: Selection::default(),
            sample_size: None,
            seed: 0,
            limits: Limits::default(),
            topic_count: topic_count(),
            group_count: GroupCount::default(),
            embeddings: Embeddings::default(),
            controls: Controls::default(),
            timeline: None,
            time_zone: None,
        }
    }
}
