//! Typed evidence and query parameters, independent of question planning.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionFacet")]
pub enum Facet {
    Goal,
    Outcome,
    Friction,
    Choice,
    Topic,
}

impl Facet {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Goal => "goal",
            Self::Outcome => "outcome",
            Self::Friction => "friction",
            Self::Choice => "choice",
            Self::Topic => "topic",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionNoteKind")]
pub enum NoteKind {
    Sentence,
    Friction,
    Choice,
}

impl NoteKind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sentence => "sentence",
            Self::Friction => "friction",
            Self::Choice => "choice",
        }
    }
}

/// A builder request in a small typed shape: catalogue measures or
/// aggregates of a grain's fields, grouped and filtered by its fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionMeasure")]
pub struct Measure {
    /// The grain; null for the measures' own.
    #[serde(default)]
    pub grain: Option<crate::analytics::builder::Grain>,
    /// Catalogue measure names.
    pub measures: Vec<String>,
    pub aggregates: Vec<Aggregate>,
    /// Fields to group by.
    pub group_by: Vec<String>,
    /// Group by day, week or month of the grain's time; null for none.
    #[serde(default)]
    pub per: Option<crate::analytics::builder::TimeBucket>,
    /// Each keeps rows whose field is one of the values.
    pub filters: Vec<FieldFilter>,
    /// Rows kept, largest first by the first measure; at most 50.
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionAggregate")]
pub struct Aggregate {
    pub op: AggregateOp,
    /// The field; null to count rows.
    #[serde(default)]
    pub field: Option<String>,
    pub alias: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionAggregateOp")]
pub enum AggregateOp {
    Count,
    CountDistinct,
    Sum,
    Mean,
    Max,
    Min,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionFieldFilter")]
pub struct FieldFilter {
    pub field: String,
    /// The values kept, exactly.
    pub values: Vec<String>,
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
