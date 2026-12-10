//! The reflection contract, mirrored from `insights/src/mash/insights/reflection/models.py`.
//! Mash Insights computes and checks everything here; these types only carry it.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Inclusive start and exclusive end (RFC 3339), and the zone local days are read in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Period {
    pub start: String,
    pub end: String,
    pub time_zone: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatRef {
    pub source_id: String,
    pub chat_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MessageRef {
    pub source_id: String,
    pub chat_id: String,
    pub message_id: String,
}

/// The period's facts, measured by Mash without a model.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub kind: ContextKind,
    pub format_version: u32,
    pub period: Period,
    pub source_revision: String,
    /// Changes only when the period's own dialogue changes.
    pub history_fingerprint: String,
    pub coverage: Coverage,
    pub read: Read,
    pub numbers: Numbers,
    pub repositories: Vec<RepositoryShare>,
    pub agents: Vec<AgentShare>,
    pub machines: Vec<MachineShare>,
    pub chats: Vec<ContextChat>,
    pub repeated_instructions: Vec<RepeatedInstruction>,
    pub repeated_commands: Vec<RepeatedCommand>,
    pub interruptions: Option<Interruptions>,
    pub late_sessions: LateSessions,
    pub sample: Vec<SampleMessage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContextKind {
    ReflectionContext,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub sources: Vec<crate::analytics::Source>,
    pub warnings: Vec<String>,
    pub chats_in_period: u64,
    pub chats_listed: u64,
    pub subagent_chats_excluded: u64,
    pub undated_messages: u64,
    pub messages_read: u64,
    pub sample_messages: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub chats: u64,
    pub agents: Vec<String>,
    pub machines: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Numbers {
    pub busiest_weekday: Option<Weekday>,
    #[schemars(range(max = 23))]
    pub peak_hour: Option<u8>,
    pub days_active: u64,
    pub days_in_period: u64,
    pub prompts: u64,
    pub automated_messages_excluded: u64,
    pub copied_prompts_excluded: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepositoryShare {
    pub name: String,
    pub share: f64,
    pub chats: u64,
    pub prompts: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentShare {
    pub agent: String,
    pub share: f64,
    pub chats: u64,
    pub prompts: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MachineShare {
    pub node: String,
    pub share: f64,
    pub chats: u64,
    pub prompts: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextChat {
    #[serde(rename = "ref")]
    pub reference: ChatRef,
    pub title: String,
    pub first_prompt: String,
    pub repository: Option<String>,
    pub agent: String,
    pub machine: String,
    pub prompts: u64,
    pub started_at: Option<String>,
    /// How the chat began, when the history records it.
    #[serde(default)]
    pub started: Option<Started>,
    pub cluster: Option<String>,
}

/// Whether a person began a chat in the agent's app, or a program ran the
/// agent headless (`claude -p`, `codex exec`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Started {
    Interactive,
    Headless,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepeatedInstruction {
    pub text: String,
    pub chats: u64,
    pub messages: Vec<MessageRef>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepeatedCommand {
    pub command: String,
    pub chats: u64,
    pub messages: Vec<MessageRef>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Interruptions {
    pub count: u64,
    pub chats: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LateSessions {
    pub after_hour: u8,
    pub before_hour: u8,
    pub sessions: u64,
    pub top_repository: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SampleMessage {
    #[serde(rename = "ref")]
    pub reference: MessageRef,
    pub role: Role,
    pub text: String,
    pub truncated: bool,
}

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
    #[schemars(length(min = 1, max = 3))]
    pub observations: Vec<Observation>,
    pub suggestion: Suggestion,
    #[schemars(length(min = 2, max = 3))]
    pub questions: Vec<Question>,
    #[serde(default)]
    #[schemars(length(max = 160))]
    pub time_pattern: Option<String>,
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
    #[schemars(length(max = 90))]
    pub title: String,
    #[schemars(length(max = 240))]
    pub detail: String,
    #[schemars(length(min = 1, max = 5))]
    pub evidence: Vec<Quote>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Suggestion {
    #[schemars(length(max = 120))]
    pub title: String,
    #[schemars(length(max = 240))]
    pub detail: String,
    #[schemars(length(min = 1, max = 5))]
    pub evidence: Vec<Quote>,
    #[serde(default)]
    #[schemars(length(max = 3))]
    pub actions: Vec<Action>,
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
    #[schemars(length(max = 140))]
    pub text: String,
    /// A prompt to prefill in the person's agent.
    #[schemars(length(max = 600))]
    pub prompt: String,
}

/// Interruption markers in one chat of the period, counted by the service.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InterruptedChat {
    pub source_id: String,
    pub chat_id: String,
    pub count: u64,
}

/// A period's facts with its saved writeup, if one is current.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reflection {
    pub context: Box<Context>,
    pub writeup: Option<Box<Writeup>>,
    pub writeup_state: WriteupState,
    #[serde(default)]
    pub stale_reason: Option<StaleReason>,
    #[serde(default)]
    pub saved_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WriteupState {
    None,
    Current,
    Stale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StaleReason {
    /// The period gained or changed history since the writeup was saved.
    HistoryChanged,
}

/// A writeup to check against its period's history and keep.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Save {
    /// The machines the writeup reflects on, as given when reading it; omit for all.
    #[serde(default)]
    pub nodes: Option<Vec<String>>,
    pub writeup: Box<Writeup>,
}
