//! The reflection contract, mirrored from `insights/src/mash/insights/reflection/models.py`.
//! Mash Insights computes and checks everything here; these types only carry it.
use super::writeup::Writeup;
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
    /// Lines that say nearly the same thing in other words.
    #[serde(default)]
    pub similar_instructions: Vec<SimilarInstruction>,
    /// Always empty: tool rows carry no command text.
    pub repeated_commands: Vec<RepeatedCommand>,
    pub interruptions: Option<Interruptions>,
    /// Signs of friction in the person's prompts, with a sample to judge.
    #[serde(default)]
    pub friction: FrictionFacts,
    /// The period's largest repositories with enough chats a person began.
    #[serde(default)]
    pub projects: Vec<Project>,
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
    /// Interruption markers in the chat; null when they were not counted.
    #[serde(default)]
    pub interruptions: Option<u64>,
    /// Its friction signals; null in a headless chat.
    #[serde(default)]
    pub friction: Option<ChatFriction>,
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
    /// Independent lines of work it was typed in.
    pub chats: u64,
    /// Times it was typed afresh in all.
    #[serde(default)]
    pub times: u64,
    pub messages: Vec<MessageRef>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SimilarInstruction {
    /// The wording typed most often.
    pub text: String,
    pub variants: u64,
    pub chats: u64,
    pub times: u64,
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

/// A friction signal: `after_interruption` and `re_ask` are structural and
/// read in any language; `phrase_match` is an English-only heuristic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    /// The person's first prompt after interrupting the agent.
    AfterInterruption,
    /// A prompt that closely repeats the person's previous one in the chat.
    ReAsk,
    /// A heuristic: English phrases a correction opens with.
    PhraseMatch,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignalCount {
    pub prompts: u64,
    pub chats: u64,
}

/// Friction signals in chats a person began.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrictionCounts {
    /// Null when interruptions or their positions were not counted.
    pub after_interruption: Option<SignalCount>,
    pub re_asks: SignalCount,
    /// A heuristic, English-only; never the headline count.
    pub phrase_matches: SignalCount,
}

/// The period's friction signals, with a bounded sample for a writer.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrictionFacts {
    pub after_interruption: Option<SignalCount>,
    pub re_asks: SignalCount,
    pub phrase_matches: SignalCount,
    /// The prompts the signals were looked for in.
    pub prompts_read: u64,
    pub sample: Vec<FrictionPrompt>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrictionPrompt {
    #[serde(rename = "ref")]
    pub reference: MessageRef,
    pub signals: Vec<Signal>,
    pub text: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatFriction {
    pub after_interruption: Option<u64>,
    pub re_asks: u64,
    pub phrase_matches: u64,
}

/// One of the period's largest repositories, with its own habits' facts.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub name: String,
    pub chats: u64,
    /// Chats a person began here, not started headless.
    pub person_chats: u64,
    pub prompts: u64,
    pub share: f64,
    pub interruptions: Option<Interruptions>,
    pub friction: FrictionCounts,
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

/// Interruption markers in one chat of the period, counted by the service.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InterruptedChat {
    pub source_id: String,
    pub chat_id: String,
    pub count: u64,
    /// The markers' message ordinals, so the prompt after each can be found.
    #[serde(default)]
    pub ordinals: Vec<u64>,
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
