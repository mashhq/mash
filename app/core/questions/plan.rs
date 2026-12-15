//! A question's plan: the evidence it needs, each piece from the cheapest
//! rung of the ladder that can supply it. A plan is data, written by the
//! calling agent or by the configured model, and checked here against a
//! fixed set of lookups and caps before anything runs: it names lookups
//! and words, never SQL.
//!
//! The ladder, cheapest first: 0 saved memory; 1 lookups and measures over
//! the analytical views, stored annotations and chapter notes included; 2
//! classical analysis in the Insights runtime (grouping phrases, ordered
//! steps); 3 a model reading what earlier steps found; 4 a model reading
//! chats themselves, only after the person approved its estimate; 5 what
//! history does not record.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Steps in one plan.
pub const MAX_STEPS: usize = 8;
/// Words one lookup matches.
pub const MAX_WORDS: usize = 12;
/// Chats a model may read in one plan.
pub const MAX_READ_CHATS: u32 = 12;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionPlan")]
pub struct Plan {
    /// The pieces of evidence the question needs, in ladder order: each
    /// from the cheapest rung that can supply it, a later step reading what
    /// earlier ones found.
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionStep")]
pub struct Step {
    /// A short name later steps refer to: lowercase letters, digits and
    /// underscores, starting with a letter.
    pub id: String,
    /// The piece of evidence this step supplies, in a few words.
    pub need: String,
    /// When what is measured stands in for what was asked (time running
    /// test commands for time spent on tests), what it stands in for and
    /// how; null when it measures the thing itself.
    #[serde(default)]
    pub proxy: Option<String>,
    pub method: Method,
}

/// One lookup from the fixed set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "QuestionMethod")]
pub enum Method {
    /// Rung 0: saved memory records (decisions, preferences, notes) whose
    /// text holds any of the words.
    Memory { words: Vec<String> },
    /// Rung 1: a number from the analytics builder's catalogue.
    Measure(Measure),
    /// Rung 1: claims stored annotations make, each citing a message:
    /// goals, outcomes, friction, the person's choices (value design,
    /// technology or process) and topics.
    Facts {
        facet: Facet,
        /// A goal category, an outcome, or a choice's kind; null for any.
        #[serde(default)]
        value: Option<String>,
        words: Vec<String>,
        /// Only the chats an earlier step found.
        #[serde(default)]
        chats_from: Option<String>,
    },
    /// Rung 1: chapter notes: summary sentences, friction and choices, each
    /// citing a message.
    Notes {
        #[serde(default)]
        note: Option<NoteKind>,
        words: Vec<String>,
        #[serde(default)]
        chats_from: Option<String>,
    },
    /// Rung 1: the summaries written of whole chats.
    Summaries {
        words: Vec<String>,
        #[serde(default)]
        chats_from: Option<String>,
    },
    /// Rung 1: topics and how many chats each covers.
    Topics { words: Vec<String> },
    /// Rung 2: similar phrases an earlier step found, grouped.
    Group { of: String },
    /// Rung 2: the steps that recur, in order, across the chats an earlier
    /// notes step found; with anchor words, the ones that come before
    /// whatever matches them.
    Sequence { of: String, anchor: Vec<String> },
    /// Rung 3: a model reads what earlier steps found.
    Read { of: Vec<String> },
    /// Rung 4: a model reads chats themselves, after the person approves
    /// the estimate. Chats from an earlier step, else the scope's latest.
    ReadChats {
        #[serde(default)]
        chats_from: Option<String>,
        chats: u32,
    },
    /// Rung 5: something the question needs that history does not record.
    Unrecorded { what: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
    /// The values kept; a value ending in `*` keeps those starting with it.
    pub values: Vec<String>,
}

/// The rung a method stands on.
impl Method {
    pub const fn rung(&self) -> u8 {
        match self {
            Self::Memory { .. } => 0,
            Self::Measure(_)
            | Self::Facts { .. }
            | Self::Notes { .. }
            | Self::Summaries { .. }
            | Self::Topics { .. } => 1,
            Self::Group { .. } | Self::Sequence { .. } => 2,
            Self::Read { .. } => 3,
            Self::ReadChats { .. } => 4,
            Self::Unrecorded { .. } => 5,
        }
    }

    pub const fn name(&self) -> &'static str {
        match self {
            Self::Memory { .. } => "memory",
            Self::Measure(_) => "measure",
            Self::Facts { .. } => "facts",
            Self::Notes { .. } => "notes",
            Self::Summaries { .. } => "summaries",
            Self::Topics { .. } => "topics",
            Self::Group { .. } => "group",
            Self::Sequence { .. } => "sequence",
            Self::Read { .. } => "read",
            Self::ReadChats { .. } => "read_chats",
            Self::Unrecorded { .. } => "unrecorded",
        }
    }

    /// Whether its results are rows of text that cite chats.
    pub(super) const fn finds_text(&self) -> bool {
        matches!(
            self,
            Self::Memory { .. } | Self::Facts { .. } | Self::Notes { .. } | Self::Summaries { .. }
        )
    }

    /// The earlier steps it reads.
    pub fn reads(&self) -> Vec<&str> {
        match self {
            Self::Facts { chats_from, .. }
            | Self::Notes { chats_from, .. }
            | Self::Summaries { chats_from, .. }
            | Self::ReadChats { chats_from, .. } => chats_from.iter().map(String::as_str).collect(),
            Self::Group { of } | Self::Sequence { of, .. } => vec![of.as_str()],
            Self::Read { of } => of.iter().map(String::as_str).collect(),
            Self::Memory { .. }
            | Self::Measure(_)
            | Self::Topics { .. }
            | Self::Unrecorded { .. } => Vec::new(),
        }
    }
}

impl Plan {
    /// Whether a step reads chats with a model, which needs approval.
    pub fn reads_chats(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step.method, Method::ReadChats { .. }))
    }

    /// A digest of the plan, which an approval names.
    pub fn digest(&self) -> String {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        blake3::hash(&bytes).to_hex().to_string()
    }
}

pub(super) fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && id.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}
