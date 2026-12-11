//! The reflection contract, mirrored from `insights/src/mash/insights/reflection/models.py`.
//! Mash Insights computes and checks everything here; these types only carry it.
use super::writeup::Writeup;
pub use crate::config::DecisionService;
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
    /// Prompts a decision service judged pushback, with a sample to cite;
    /// null when none scored the period, and `friction_unmeasured` says why.
    #[serde(default)]
    pub friction: Option<FrictionFacts>,
    #[serde(default)]
    pub friction_unmeasured: Option<FrictionUnmeasured>,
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
    /// Its prompts judged pushback; null in a headless chat or when
    /// friction was not measured.
    #[serde(default)]
    pub pushback: Option<u64>,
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

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SignalCount {
    pub prompts: u64,
    pub chats: u64,
}

/// Why a period carries no friction counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FrictionUnmeasured {
    /// No decision service scored it: `[decisions]` is not configured, or
    /// the month was not written with it.
    NotScored,
    /// It had more candidate prompts than `[decisions] max_prompts_per_month`.
    TooManyPrompts,
}

/// Pushback in chats a person began, as a decision service judged it.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrictionFacts {
    pub service: DecisionService,
    pub model: String,
    /// Names the scorer: scores by another are measured again.
    pub scorer: String,
    pub threshold: f64,
    pub prompts_scored: u64,
    pub input_tokens: u64,
    /// Prompts scored at or above the threshold, and the chats holding them.
    pub pushback: SignalCount,
    /// The highest-scored of those, at most a few per chat.
    pub sample: Vec<FrictionPrompt>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrictionPrompt {
    #[serde(rename = "ref")]
    pub reference: MessageRef,
    pub score: f64,
    pub text: String,
    pub truncated: bool,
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
    /// Prompts judged pushback here; null when friction was not measured.
    pub pushback: Option<SignalCount>,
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

/// A decision service's score for one candidate prompt.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PromptScore {
    #[serde(rename = "ref")]
    pub reference: MessageRef,
    pub score: f64,
    /// Names what the service read to give the score, as the candidate did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
}

/// A decision service's scores for the candidate prompts judged this time,
/// sent with the reflection: they join the period's kept scores by the same
/// scorer, and its facts count pushback from them all.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pushback {
    pub service: DecisionService,
    pub model: String,
    pub scorer: String,
    pub threshold: f64,
    pub input_tokens: u64,
    pub scores: Vec<PromptScore>,
    /// Set, with no scores, when the period had more candidates than allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<Skipped>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Skipped {
    TooManyPrompts,
}

/// A period's facts scored by a decision service, to read and keep.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Scored {
    #[serde(default)]
    pub nodes: Option<Vec<String>>,
    pub period: Period,
    pub pushback: Pushback,
}

/// Ask for a period's candidate prompts, at most `limit` of them.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Prompts {
    #[serde(default)]
    pub nodes: Option<Vec<String>>,
    pub period: Period,
    pub limit: u32,
    /// The scorer about to judge them: candidates whose kept score by it
    /// still stands are left out. Omit for every candidate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scorer: Option<String>,
}

/// One prompt for a decision service: all it reads.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CandidatePrompt {
    #[serde(rename = "ref")]
    pub reference: MessageRef,
    /// The end of the agent's message before the prompt.
    pub agent_said: String,
    /// The prompt's opening.
    pub person_wrote: String,
    /// Names those two texts, to send back with the score.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PromptsKind {
    ReflectionPromptsResult,
}

/// The period's candidate prompts still to judge; none when the period has
/// more than the limit.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Candidates {
    pub kind: PromptsKind,
    /// Candidates in the period.
    pub prompts: u64,
    pub candidates: Vec<CandidatePrompt>,
    /// Kept scores that still stand, so their prompts are not named.
    #[serde(default)]
    pub reused: u64,
    /// Kept scores that no longer stand: the prompt left the period, reads
    /// differently, or another scorer judged it.
    #[serde(default)]
    pub dropped: u64,
}
