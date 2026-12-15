//! What a question comes back as: the plan that ran, what each step found,
//! the written answer when a model wrote one, how it was made, what it
//! covers, and what it cost.
use super::plan::Plan;
use crate::analytics::{FieldCoverage, QueryScope};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionAnswer")]
pub struct Answer {
    pub question: String,
    pub plan: Plan,
    pub scope: QueryScope,
    /// How the answer was made, one line per rung it rests on, cheapest
    /// first, such as "Counted from 41 chats" or "A model's reading of 12
    /// chats".
    pub how: Vec<How>,
    /// The written answer, each part citing what it rests on; empty when
    /// the caller reads the evidence itself, or nothing has run yet.
    pub parts: Vec<Part>,
    pub steps: Vec<StepResult>,
    /// What the derived fields the steps read cover of the scope's chats.
    pub coverage: Vec<FieldCoverage>,
    /// What the question needs that history does not record.
    pub unrecorded: Vec<String>,
    /// Reading chats with a model is waiting for the person to approve this
    /// estimate; nothing a model would read has been sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<Estimate>,
    pub spend: Spend,
    pub elapsed_ms: u64,
    /// The history revision the lookups read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_revision: Option<String>,
    /// A kept answer to the same question over the same scope, reused
    /// because history has not changed since; nothing ran.
    #[serde(default)]
    pub reused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionHow")]
pub struct How {
    pub rung: u8,
    pub label: String,
    /// The distinct chats this rung's evidence comes from.
    pub chats: u64,
    /// Whether it stands in for what was asked; see the steps' `proxy`.
    pub proxy: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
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
    /// Waiting for the person's approval of the estimate.
    Waiting,
    /// Left for the calling agent to do with what earlier steps found.
    Yours,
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
    /// Rows of text, each with a handle an answer cites it by.
    pub items: Vec<Item>,
    /// Numbers, each from a query, with a handle.
    pub figures: Vec<Figure>,
    /// Groups of similar phrases (rung 2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
    /// Ordered steps that recur (rung 2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<Pattern>,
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
    /// What it is: a facet, a note kind, summary, memory or line.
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

/// What reading chats with a model would take, before it is approved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionEstimate")]
pub struct Estimate {
    pub chats: u64,
    pub characters: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// US dollars, where the model service lists its prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Approve by sending it back with the same question, scope and plan.
    pub token: String,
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
}
