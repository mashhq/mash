//! The reflection writeup, mirrored from
//! `insights/src/mash/insights/reflection/writeup_models.py`. Mash Insights
//! checks citations and counts shares; these types only carry them.
use super::{ChatRef, Period};
use mash_model::topic_icon::TopicIcon;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A reflection written by a model; Mash checks its citations and counts its topics.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Writeup {
    pub kind: WriteupKind,
    pub format_version: u32,
    pub period: Period,
    pub source_revision: String,
    pub generated_by: Generator,
    pub generated_at: String,
    #[schemars(length(max = 90))]
    pub headline: String,
    #[schemars(length(max = 400))]
    pub summary: String,
    #[schemars(length(min = 3, max = 8))]
    pub topics: Vec<Topic>,
    /// What the chats' work attended to; a chat may have none.
    #[schemars(length(max = 11))]
    pub areas: Vec<AreaTag>,
    #[schemars(length(min = 1, max = 3))]
    pub observations: Vec<Observation>,
    /// Tendencies for each of the context's projects.
    #[schemars(length(max = 3))]
    pub projects: Vec<ProjectHabits>,
    #[schemars(length(min = 1, max = 3))]
    pub frictions: Vec<Friction>,
    #[schemars(length(max = 4))]
    pub automations: Vec<Automation>,
    #[schemars(length(min = 2, max = 3))]
    pub questions: Vec<Question>,
    #[serde(default)]
    #[schemars(length(max = 160))]
    pub time_pattern: Option<String>,
    /// The topic icon for `time_pattern`.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub time_pattern_icon: Option<TopicIcon>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WriteupKind {
    Reflection,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Generator {
    pub via: Via,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    Agent,
    Mashy,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Topic {
    #[schemars(length(max = 40))]
    pub name: String,
    /// What it is about, from the fixed list of topic icons. Mashy picks
    /// it; one written before icons has none and is drawn with a fallback.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
    #[schemars(length(max = 120))]
    pub description: String,
    #[schemars(length(min = 1, max = 200))]
    pub chats: Vec<ChatRef>,
    /// Counted by Mash: the topic's chats as a fraction of the period's chats.
    #[serde(default)]
    pub share: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Quote {
    pub source_id: String,
    pub chat_id: String,
    pub message_id: String,
    /// Exact words from that message's text.
    #[schemars(length(min = 1, max = 200))]
    pub quote: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    /// What it is about, from the fixed list of topic icons. Mashy picks
    /// it; one written before icons has none and is drawn with a fallback.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
    #[schemars(length(max = 90))]
    pub title: String,
    #[schemars(length(max = 240))]
    pub detail: String,
    #[schemars(length(min = 1, max = 5))]
    pub evidence: Vec<Quote>,
}

/// What the person may choose to do; nothing here is applied by Mash.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Memory { statement: String },
    Skill { name: String, body: String },
    AgentsMd { path: String, diff: String },
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Question {
    /// What it is about, from the fixed list of topic icons. Mashy picks
    /// it; one written before icons has none and is drawn with a fallback.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
    #[schemars(length(max = 140))]
    pub text: String,
    /// A prompt to prefill in the person's agent.
    #[schemars(length(max = 600))]
    pub prompt: String,
}

/// What a chat's work attended to, beyond its subject. Mashy tags each chat
/// with up to two; Mash counts the shares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    UiUx,
    Performance,
    Reliability,
    CodeQuality,
    Testing,
    Docs,
    ToolingDeploy,
    SecurityPrivacy,
    ProductStrategy,
    DataResearch,
    Communication,
}

impl Area {
    /// Every area, in the order Mashy is told them.
    pub const ALL: [Self; 11] = [
        Self::UiUx,
        Self::Performance,
        Self::Reliability,
        Self::CodeQuality,
        Self::Testing,
        Self::Docs,
        Self::ToolingDeploy,
        Self::SecurityPrivacy,
        Self::ProductStrategy,
        Self::DataResearch,
        Self::Communication,
    ];
}

/// An area and the chats tagged with it.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AreaTag {
    pub area: Area,
    #[schemars(length(min = 1, max = 300))]
    pub chats: Vec<ChatRef>,
    /// Counted by Mash: the area's chats as a fraction of the period's chats.
    #[serde(default)]
    pub share: Option<f64>,
    /// Counted by Mash: the area's share of each habit project's chats.
    #[serde(default)]
    pub projects: Vec<ProjectShare>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectShare {
    pub name: String,
    pub share: f64,
    pub chats: u64,
}

/// Tendencies in one of the context's projects, cited from its own chats.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectHabits {
    pub repository: String,
    #[schemars(length(min = 1, max = 2))]
    pub tendencies: Vec<Observation>,
}

/// Something that keeps slowing the work, and how to get around it.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Friction {
    /// What it is about, from the fixed list of topic icons. Mashy picks
    /// it; one written before icons has none and is drawn with a fallback.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
    #[schemars(length(max = 90))]
    pub title: String,
    #[schemars(length(max = 240))]
    pub detail: String,
    #[schemars(length(min = 1, max = 5))]
    pub evidence: Vec<Quote>,
    pub fix: Fix,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fix {
    /// What it is about, from the fixed list of topic icons. Mashy picks
    /// it; one written before icons has none and is drawn with a fallback.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
    #[schemars(length(max = 120))]
    pub title: String,
    #[schemars(length(max = 240))]
    pub detail: String,
    #[serde(default)]
    #[schemars(length(max = 3))]
    pub actions: Vec<Action>,
}

/// Something the person keeps asking for, and a way to stop asking.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Automation {
    /// What it is about, from the fixed list of topic icons. Mashy picks
    /// it; one written before icons has none and is drawn with a fallback.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
    pub based_on: RepeatSource,
    /// The writer's paraphrase of what is asked.
    #[schemars(length(max = 160))]
    pub instruction: String,
    /// Counted by Mash from the repeat it rests on.
    pub times: u64,
    pub chats: u64,
    #[schemars(length(min = 1, max = 5))]
    pub evidence: Vec<Quote>,
    pub automation: AutomationDraft,
}

/// The context's repeat an automation rests on, numbered from 1.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepeatSource {
    pub kind: RepeatKind,
    #[schemars(range(min = 1))]
    pub n: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RepeatKind {
    /// One of `repeated_instructions`.
    Instruction,
    /// One of `similar_instructions`.
    Similar,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AutomationDraft {
    pub kind: AutomationKind,
    #[schemars(length(max = 90))]
    pub title: String,
    #[schemars(length(max = 240))]
    pub detail: String,
    /// The rule, skill, hook, script or note itself, for the person to adapt.
    #[schemars(length(max = 2000))]
    pub draft: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AutomationKind {
    AgentsMdRule,
    Skill,
    Hook,
    Script,
    Memory,
}
