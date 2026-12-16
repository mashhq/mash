//! Annotations: facts a model wrote about one chat when the person asked,
//! each citing a message of it. The service writes them, after an estimate
//! the person confirmed, with the model service its own configuration names
//! for the group; they are a derived cache, never exported, deleted when the
//! chat is forgotten and stale once the chat changes.
use crate::history::analytics::QueryScope;
use serde::{Deserialize, Serialize};

pub mod background;
mod check;
mod correction;
mod facts;
mod input;
mod notes;
pub use check::{
    Dialogue, MAX_CHOICES, MAX_FRICTION, MAX_TOPICS, QUOTE, STATEMENT, SUBJECT, check_citation,
    check_facts, topic_problem,
};
pub use correction::{Correct, Corrected, Correction, WRONG, revision};
pub use facts::{ChoiceKind, Claim, Fact, Goal, Outcome};
pub use input::{
    BUDGET, LINE_OVERHEAD, Line, OTHER_LINE, PERSON_LINE, Section, Speaker, clip, collapse, cost,
    select,
};
pub use notes::{
    CHAPTER_BUDGET, ChapterNote, ItemKind, NOTE_CHOICES, NOTE_FRICTION, NOTE_SENTENCES, NoteItem,
    SUMMARY_CHARACTERS, SUMMARY_SENTENCES, SummarySentence, item_id,
};

/// Chats one run may send, whatever a group's configuration allows.
pub const MAX_RUN: usize = 1000;

/// What writes a kind of annotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Annotator {
    /// Goal, outcome, friction and choices, from the chat's dialogue.
    ChatFacets,
}

impl Annotator {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ChatFacets => "chat_facets",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        (text == "chat_facets").then_some(Self::ChatFacets)
    }
}

/// One chat, by the machine that holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotationChat")]
pub struct ChatRef {
    pub node_id: String,
    pub chat_id: String,
}

/// Which chats to annotate: those a report's scope selects on the chosen
/// machines, or the chats named.
#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotationSelection")]
pub struct Selection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<QueryScope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chats: Option<Vec<ChatRef>>,
    /// Send the chats whose annotation failed for their current content
    /// again; otherwise they are left as they are.
    #[serde(default)]
    pub retry_failed: bool,
}

/// What a run over a selection would do and cost, before anything is sent.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "AnnotationEstimate")]
pub struct Estimate {
    /// Names this estimate; starting a run must give it back, and is refused
    /// when the selection no longer gives the same estimate.
    pub token: String,
    pub annotator: Annotator,
    pub annotator_version: u32,
    pub model: String,
    /// The host of the model service the chats' dialogue would be sent to.
    pub service: String,
    /// Chats the selection holds.
    pub selected: u64,
    /// Chats a run would send to the model service.
    pub to_annotate: u64,
    /// Chats already annotated by this version for their current content.
    pub current: u64,
    /// Chats whose annotation failed for their current content; sent only
    /// when the selection asks to retry them.
    pub failed_before: u64,
    /// Subagent chats and chats with no dialogue from the person: recorded
    /// as excluded, without a request.
    pub excluded: u64,
    /// Estimated tokens of both passes, from the stored dialogue lengths.
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Chapters of the chats to send that need a note written, and those
    /// whose note is kept from before.
    #[serde(default)]
    pub chapters: u64,
    #[serde(default)]
    pub chapters_kept: u64,
    /// The part of the estimated tokens the chapter notes take.
    #[serde(default)]
    pub note_input_tokens: u64,
    #[serde(default)]
    pub note_output_tokens: u64,
    /// Approximate cost in US dollars, when the service lists its prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Chats one run may send for this group.
    pub run_limit: u64,
    /// Tokens this group may spend in the calendar month, if limited, and
    /// what its runs this month have spent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month_limit: Option<u64>,
    pub month_used: u64,
    /// Output tokens per request the estimate counts on, reasoning included,
    /// when earlier replies of this model measured more than the reply alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_per_request: Option<u64>,
    /// What the run would do of the group's topics after its chats; its
    /// tokens are in the totals above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topics: Option<super::topics::Estimate>,
    /// The same for the subjects of the chats' choices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subjects: Option<super::topics::Estimate>,
}

/// Who asked for a run.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AnnotationRequester")]
pub enum Requester {
    /// The person, from the dashboard.
    #[default]
    Person,
    /// The person's agent, through Mash's MCP tool, after the person agreed.
    Agent,
    /// The service's background annotation, after the person opted in and
    /// approved its version. Never asked for over the API.
    #[serde(skip)]
    Schedule,
}

impl Requester {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Agent => "agent",
            Self::Schedule => "schedule",
        }
    }
}

/// Start a run, confirming an estimate.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotationStart")]
pub struct Start {
    pub selection: Selection,
    pub token: String,
    /// Who asked: the person from the dashboard (when left out), or their
    /// agent. Runs record it.
    #[serde(default)]
    pub requested_by: Requester,
}

/// Where a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Running,
    Finished,
    Cancelled,
    /// It stopped before every chat was sent, for the reason given.
    Stopped,
    /// The service stopped while it ran.
    Interrupted,
}

impl RunState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Finished => "finished",
            Self::Cancelled => "cancelled",
            Self::Stopped => "stopped",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Running,
            Self::Finished,
            Self::Cancelled,
            Self::Stopped,
            Self::Interrupted,
        ]
        .into_iter()
        .find(|state| state.as_str() == text)
    }
}

/// One run: what it was asked to do, how far it got and what it spent.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "AnnotationRun")]
pub struct Run {
    pub id: String,
    pub state: RunState,
    pub annotator: Annotator,
    pub annotator_version: u32,
    pub model: String,
    pub service: String,
    /// Milliseconds since the epoch.
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    /// Chats it was to send, and those done, failed and excluded so far.
    pub planned: u64,
    pub done: u64,
    pub failed: u64,
    pub excluded: u64,
    /// Chapter notes it was to write, and those written so far.
    #[serde(default)]
    pub chapters_planned: u64,
    #[serde(default)]
    pub chapters_done: u64,
    pub estimated_input_tokens: u64,
    pub estimated_output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_cost_usd: Option<f64>,
    /// Tokens the service reported, and the approximate cost of them.
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Why it stopped early.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Sent by the service's background annotation, not asked for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    /// Requests sent, and the reasoning tokens among the output tokens
    /// where the service reported them.
    #[serde(default)]
    pub requests: u64,
    #[serde(default)]
    pub reasoning_tokens: u64,
    /// What the service said it charged, for the requests that reported it.
    /// `cost_usd` is that plus, for any other requests, their tokens at the
    /// service's listed prices; `cost_estimated` says whether any were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charged_cost_usd: Option<f64>,
    #[serde(default)]
    pub cost_estimated: bool,
    /// It stopped because it would have spent more than the estimate the
    /// person approved, plus the group's margin; what it wrote is kept, and
    /// a new estimate covers the rest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub over_estimate: bool,
    /// Why the group's topics were not brought up to date after its chats,
    /// if they were not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topics_message: Option<String>,
}

/// The group's run in progress, else its latest, and whether the group may
/// annotate at all.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "AnnotationRunStatus")]
pub struct RunStatus {
    /// Whether the service's configuration names a model service for this
    /// group and its key is set.
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Run>,
    /// What the group's runs spent this calendar month (UTC), when it may
    /// annotate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<MonthSpend>,
}

/// A group's annotation spend in the calendar month, and its limit.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "AnnotationMonth")]
pub struct MonthSpend {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Dollars: what the service charged where it reported it, else the
    /// tokens at its listed prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Whether any of `cost_usd` is estimated rather than charged.
    #[serde(default)]
    pub cost_estimated: bool,
    /// Tokens the group may spend in the month, when limited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

/// Ask for the group's run.
#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotationRunRequest")]
pub struct RunRequest {}

/// Stop a run after the chat it is sending.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotationCancel")]
pub struct Cancel {
    pub id: String,
}

/// How an annotation stands against its chat now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Written for the chat as it is now.
    Current,
    /// The chat changed since.
    Stale,
    /// The model's reply failed Mash's checks, or the request failed.
    Failed,
    /// Not sent: a subagent chat, or one with no dialogue from the person.
    Excluded,
}

/// Who wrote an annotation as it stands.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AnnotationSource")]
pub enum Source {
    /// The model service the service's configuration names.
    #[default]
    Model,
    /// A person's agent.
    Agent,
    /// The person, correcting what a model wrote.
    Person,
}

impl Source {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Agent => "agent",
            Self::Person => "person",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Model, Self::Agent, Self::Person]
            .into_iter()
            .find(|source| source.as_str() == text)
    }
}

/// One chat's latest annotation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ChatAnnotation")]
pub struct Annotation {
    pub annotator: Annotator,
    pub annotator_version: u32,
    pub model: String,
    pub state: State,
    /// Why it failed or was excluded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Milliseconds since the epoch.
    pub written_at: i64,
    #[serde(default)]
    pub facts: Vec<Fact>,
    /// Who wrote it as it stands: a model, or the person who corrected it.
    #[serde(default)]
    pub source: Source,
    /// Names this annotation as it stands; a correction states it and is
    /// refused once the annotation changed.
    #[serde(default)]
    pub revision: String,
}

/// Ask for one chat's annotation.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ChatAnnotationRequest")]
pub struct ChatRequest {
    pub node_id: String,
    pub chat_id: String,
}

/// One chat's annotation, if it has one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ChatAnnotations")]
pub struct ChatAnnotation {
    pub chat_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotation: Option<Annotation>,
    /// The notes of the chat's chapters as they are now, in order; a chapter
    /// without a note for its current boundaries is left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<ChapterNote>,
    /// The chat's summary written over those notes, sentence by sentence
    /// with the note items each rests on, while the chapters it was written
    /// for stand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summary: Vec<SummarySentence>,
    /// The topic phrases of its latest annotation and the topics each falls
    /// under, while that annotation is current.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub topics: Vec<super::topics::ChatTopic>,
    /// The subjects of its choices, each with the subject it was merged
    /// into, while that annotation is current.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<super::topics::ChatSubject>,
}
