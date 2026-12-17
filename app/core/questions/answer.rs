//! What a question comes back as: one header every surface shows (how the
//! question was read, how each piece was made, what it covers, what it
//! cost, the saved method it ran), the written answer when a model wrote
//! one, and what each step found.
use super::plan::Plan;
use crate::analytics::{FieldCoverage, QueryScope};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionAnswer")]
pub struct Answer {
    pub question: String,
    pub header: Header,
    /// The plan that ran, or was offered; its alternatives are the other
    /// readings to re-ask by.
    pub plan: Plan,
    /// The scope, with the plan's slots resolved into it.
    pub scope: QueryScope,
    /// The written answer, each part citing what it rests on; empty when
    /// the caller reads the evidence itself, or nothing has run.
    pub parts: Vec<Part>,
    pub steps: Vec<StepResult>,
    /// What the derived fields the steps read cover of the scope's chats.
    pub coverage: Vec<FieldCoverage>,
    /// What the question needs that history does not record.
    pub unrecorded: Vec<String>,
    /// Reading chats waits for the person to approve this budget; nothing
    /// a model would read has been sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<Budget>,
    /// Annotating the chats a search found would make the next such
    /// question cheap: what it would cost.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotate: Option<AnnotateOffer>,
    /// The same method has been asked before: offer to save it.
    #[serde(default)]
    pub offer_save: bool,
    /// What the model work was estimated to take once the cheap steps had
    /// run, planning included: Mash's model's, or, when the calling agent
    /// reads the findings, its own reading's in tokens; none when the
    /// question was not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<Estimate>,
    pub spend: Spend,
    pub elapsed_ms: u64,
    /// The history revision the lookups read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<String>,
}

/// The one header the dashboard, Mashy and agents show for an answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionHeader")]
pub struct Header {
    /// What was counted or read, in one sentence.
    pub interpretation: String,
    /// `answered`, `waiting` for approval, `clarify` before answering, or
    /// `unanswerable`.
    pub state: HeaderState,
    /// How each piece was made, cheapest first.
    pub pieces: Vec<Piece>,
    /// What the notes cover, such as "Notes cover 40 of 61 chats (3 stale)".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<String>,
    /// What the model requests cost, such as "2 model requests, 4,580
    /// tokens, about US$0.01"; none when no model was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<String>,
    /// What the model work was estimated to take, such as "Estimated 14,200
    /// tokens (under one cent), at most 38,000 (about US$0.02), planning
    /// included", and whether it stopped there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate: Option<String>,
    /// The saved method that ran with only its slots filled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<SavedMatch>,
    /// Pieces no step could express.
    #[serde(default)]
    pub not_modelled: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionHeaderState")]
pub enum HeaderState {
    Answered,
    Waiting,
    Clarify,
    Unanswerable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionPiece")]
pub struct Piece {
    pub rung: u8,
    /// Such as "Counted from history", "Clustered from 12 chats", "A
    /// model's reading of 30 notes", "Read raw chats: 18 of 230 chapters".
    pub label: String,
    /// The distinct chats its evidence comes from.
    pub chats: u64,
    /// Whether it stands in for what was asked; see the steps' `proxy`.
    pub proxy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionSavedMatch")]
pub struct SavedMatch {
    pub id: String,
    /// The saved phrasing the question matched.
    pub phrasing: String,
    /// When it was saved, RFC 3339.
    pub saved_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionPart")]
pub struct Part {
    pub text: String,
    pub citations: Vec<Citation>,
    /// The figures, by handle, its numbers come from.
    pub figures: Vec<String>,
    /// The highest rung of what it cites.
    pub rung: u8,
}

/// A message, or a memory record, an answer rests on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionCitation")]
pub struct Citation {
    pub source_id: String,
    /// The machine that holds it, to open it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionStepState")]
pub enum StepState {
    Done,
    /// Waiting for the person's approval of the budget.
    Waiting,
    /// Left for the calling agent to do with what earlier steps found.
    Yours,
    /// Not run: the budget or an earlier failure stopped the plan first.
    Skipped,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionStepResult")]
pub struct StepResult {
    pub id: String,
    pub method: String,
    pub rung: u8,
    pub state: StepState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    /// Rows of text and claims, each with a handle an answer cites it by.
    pub items: Vec<Item>,
    /// Numbers, each from a query, with a handle.
    pub figures: Vec<Figure>,
    /// Groups of similar phrases (rung 2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    /// Ordered steps that recur (rung 2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<Pattern>,
    /// A model-written SELECT (rung 1b), shown as it ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sql: Option<String>,
    /// How a chapter search went (rung 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<SearchReport>,
    /// Whether a cap cut what was found.
    pub truncated: bool,
    /// The distinct chats its results come from.
    pub chats: u64,
    pub elapsed_ms: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionItem")]
pub struct Item {
    /// How an answer cites it, such as `e12`.
    pub handle: String,
    /// What it is: a facet, a note kind, summary, memory, line or claim.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    pub source_id: String,
    /// The machine that holds it, to open it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_id: Option<String>,
    /// When it was written or said, as the view gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Stale when the chat changed after it was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// A claim's sources: the items it was extracted from, by handle.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cites: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionFigure")]
pub struct Figure {
    /// How an answer cites it, such as `f3`.
    pub handle: String,
    /// What was counted, and for which group.
    pub label: String,
    pub value: f64,
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionGroup")]
pub struct Group {
    /// Words the group's phrases share most.
    pub label: String,
    /// The handles of its items, most typical first.
    pub items: Vec<String>,
    pub chats: u64,
    /// The figure that holds its size in chats.
    pub figure: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionPattern")]
pub struct Pattern {
    /// The groups' labels, in the order they recur.
    pub steps: Vec<String>,
    /// Items that show it, one per step, from one chat.
    pub example: Vec<String>,
    pub chats: u64,
    /// The figure that holds how many chats show it.
    pub figure: String,
}

/// What reading chats would take, for the person to approve: a ceiling,
/// not a list of chats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionBudget")]
pub struct Budget {
    /// Candidate chapters, and the chats they are in.
    pub candidates: u64,
    pub candidate_chats: u64,
    /// Where the candidates came from, such as "search", "notes", "topics".
    pub seeds: Vec<String>,
    /// The most chapters it will read.
    pub chapters: u64,
    /// Tokens: the likely spend, and the ceiling it never passes.
    pub likely_tokens: u64,
    pub max_tokens: u64,
    /// US dollars, where the model service lists its prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub likely_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_usd: Option<f64>,
    /// Approve by sending it back with the same question, scope and plan.
    pub token: String,
}

/// How a chapter search went.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionSearchReport")]
pub struct SearchReport {
    pub candidates: u64,
    pub tested: u64,
    pub relevant: u64,
    pub relevant_chats: u64,
    pub read: u64,
    /// budget, exhausted, misses, failed or cap.
    pub stopped: String,
    /// Each tested chapter, in the order tested, with why it was a
    /// candidate and whether it passed.
    pub tests: Vec<Tested>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionTested")]
pub struct Tested {
    pub source_id: String,
    pub chat_id: String,
    /// The chapter's first message.
    pub chapter: String,
    pub seeds: Vec<String>,
    pub relevant: bool,
}

/// What annotating chats would cost, offered beside a search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionAnnotateOffer")]
pub struct AnnotateOffer {
    pub chats: Vec<AnnotateChat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    pub tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionAnnotateChat")]
pub struct AnnotateChat {
    pub node: String,
    pub chat_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionSpend")]
pub struct Spend {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Model requests sent.
    pub requests: u32,
    /// Whether the plan passed Mash's checks without a correction.
    #[serde(default)]
    pub plan_corrected: bool,
    /// Whether the model work stopped at its estimate plus the margin,
    /// keeping what it had.
    #[serde(default)]
    pub over_estimate: bool,
}

/// What a question's model work was estimated to take, before it was sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionEstimate")]
pub struct Estimate {
    /// Tokens planning took, already spent and included below.
    pub planning_tokens: u64,
    pub likely_tokens: u64,
    pub max_tokens: u64,
    /// US dollars, where the service lists its prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub likely_cost_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost_usd: Option<f64>,
    /// Per cent past the likely estimate the work may spend before it stops
    /// (an approved budget for reading chats is its own limit).
    pub margin_percent: u32,
    /// Output tokens per request the estimate counts on, when earlier
    /// replies of the model measured more than a reply alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_per_request: Option<u64>,
}
