//! The closed set of steps a plan may use. Rung 1 lookups read the
//! analytical views through fixed statements; rung 1b is model-written SQL,
//! checked by the service and shown; rungs 2 to 4 are typed operators over
//! the chat sets and items earlier steps found, referred to by step id, so
//! a plan is a small graph Mash validates, prices and runs without asking
//! the model between steps.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One step from the fixed set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "QuestionMethod")]
pub enum Method {
    /// Rung 0: memory records holding any of the words; the person's own
    /// statements of decisions and preferences, never conclusions.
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
    /// Rung 1: claims counted by what they are about: how many chats chose
    /// each subject (a technology, a design rule) or hit each kind of
    /// friction, largest first, with a few cited examples of each. The
    /// first step for any question about tendencies.
    Tally {
        facet: Facet,
        #[serde(default)]
        value: Option<String>,
        words: Vec<String>,
    },
    /// Rung 1: chapter notes (summary sentences, friction, choices), each
    /// citing a message, in the order each chat went.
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
    /// Rung 1: the topic hierarchy's topics the words match, at every
    /// level, and how many chats each covers.
    Topics { words: Vec<String> },
    /// Rung 1: references (files, issues, pull requests, commits, URLs)
    /// counted by key, largest first.
    References {
        #[serde(default)]
        reference: Option<String>,
        words: Vec<String>,
    },
    /// Rung 1b: a SELECT the planner wrote over the documented analytical
    /// views, for what no typed step expresses. Checked and run by the
    /// service with its read-only login, and shown with its answer.
    Sql { sql: String },
    /// Rung 2: the chats of earlier steps, combined: in all of them
    /// (`all`), or in any (`any`), at most `limit`.
    FilterChats {
        of: Vec<String>,
        keep: Keep,
        limit: u32,
    },
    /// Rung 2: similar phrases an earlier step found, grouped and named by
    /// the words they share.
    GroupAndName { of: String },
    /// Rung 2: the steps that recur in order across the chats an earlier
    /// notes or facts step found, before whatever matches the anchor words.
    Sequence { of: String, anchor: Vec<String> },
    /// Rung 3: a model extracts claims about `focus` from what earlier
    /// steps found, each citing the items it rests on; from groups, per
    /// group, largest first.
    Extract { of: Vec<String>, focus: String },
    /// Rung 4, the default for reading chats: a model reads every chapter
    /// of up to `chats` chats, those an earlier step pinned down or else
    /// search's first for the question, after the person approves the
    /// budget.
    ReadChats {
        #[serde(default)]
        chats_from: Option<String>,
        chats: u32,
    },
    /// Rung 4: a budgeted search over chapters: candidates seeded by
    /// search, notes and topics, a cheap relevance test over their notes,
    /// and the stronger model reading those that pass, within a budget the
    /// person approves. Finds that something happened, never how often.
    ReadSearch {
        /// Words a chapter's notes or facts should hold to seed it.
        words: Vec<String>,
        /// Facets of stored claims that seed chapters.
        #[serde(default)]
        facets: Vec<Facet>,
        /// Only chats an earlier step found.
        #[serde(default)]
        chats_from: Option<String>,
        /// What to extract from the chapters that pass.
        focus: String,
        /// For how-often questions: test a uniform random sample of the
        /// scope's chats instead, and report the share with its interval.
        #[serde(default)]
        sample: bool,
    },
    /// Rung 5: something the question needs that history does not record.
    Unrecorded { what: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionKeep")]
pub enum Keep {
    All,
    Any,
}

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

impl Method {
    /// The rung it stands on; model-written SQL stands on rung 1.
    pub const fn rung(&self) -> u8 {
        match self {
            Self::Memory { .. } => 0,
            Self::Measure(_)
            | Self::Facts { .. }
            | Self::Tally { .. }
            | Self::Notes { .. }
            | Self::Summaries { .. }
            | Self::Topics { .. }
            | Self::References { .. }
            | Self::Sql { .. } => 1,
            Self::FilterChats { .. } | Self::GroupAndName { .. } | Self::Sequence { .. } => 2,
            Self::Extract { .. } => 3,
            Self::ReadChats { .. } | Self::ReadSearch { .. } => 4,
            Self::Unrecorded { .. } => 5,
        }
    }

    pub const fn name(&self) -> &'static str {
        match self {
            Self::Memory { .. } => "memory",
            Self::Measure(_) => "measure",
            Self::Facts { .. } => "facts",
            Self::Tally { .. } => "tally",
            Self::Notes { .. } => "notes",
            Self::Summaries { .. } => "summaries",
            Self::Topics { .. } => "topics",
            Self::References { .. } => "references",
            Self::Sql { .. } => "sql",
            Self::FilterChats { .. } => "filter_chats",
            Self::GroupAndName { .. } => "group_and_name",
            Self::Sequence { .. } => "sequence",
            Self::Extract { .. } => "extract",
            Self::ReadChats { .. } => "read_chats",
            Self::ReadSearch { .. } => "read_search",
            Self::Unrecorded { .. } => "unrecorded",
        }
    }

    /// Whether its results are rows of text that cite chats.
    pub(super) const fn finds_text(&self) -> bool {
        matches!(
            self,
            Self::Memory { .. }
                | Self::Facts { .. }
                | Self::Tally { .. }
                | Self::Notes { .. }
                | Self::Summaries { .. }
                | Self::Topics { .. }
                | Self::Extract { .. }
                | Self::ReadChats { .. }
                | Self::ReadSearch { .. }
        )
    }

    /// Whether it yields a set of chats a later step can narrow to.
    pub(super) const fn finds_chats(&self) -> bool {
        self.finds_text() || matches!(self, Self::FilterChats { .. })
    }

    /// The earlier steps it reads.
    pub fn reads(&self) -> Vec<&str> {
        match self {
            Self::Facts { chats_from, .. }
            | Self::Notes { chats_from, .. }
            | Self::Summaries { chats_from, .. }
            | Self::ReadChats { chats_from, .. }
            | Self::ReadSearch { chats_from, .. } => {
                chats_from.iter().map(String::as_str).collect()
            }
            Self::GroupAndName { of } | Self::Sequence { of, .. } => vec![of.as_str()],
            Self::FilterChats { of, .. } | Self::Extract { of, .. } => {
                of.iter().map(String::as_str).collect()
            }
            Self::Memory { .. }
            | Self::Measure(_)
            | Self::Tally { .. }
            | Self::Topics { .. }
            | Self::References { .. }
            | Self::Sql { .. }
            | Self::Unrecorded { .. } => Vec::new(),
        }
    }

    /// The same method with the steps it reads renamed by `rename`.
    pub(super) fn renamed(&self, rename: &impl Fn(&str) -> String) -> Self {
        let one = |name: &String| rename(name);
        let many = |names: &[String]| names.iter().map(|name| rename(name)).collect();
        let mut renamed = self.clone();
        match &mut renamed {
            Self::Facts { chats_from, .. }
            | Self::Notes { chats_from, .. }
            | Self::Summaries { chats_from, .. }
            | Self::ReadChats { chats_from, .. }
            | Self::ReadSearch { chats_from, .. } => *chats_from = chats_from.as_ref().map(one),
            Self::GroupAndName { of } | Self::Sequence { of, .. } => *of = one(of),
            Self::FilterChats { of, .. } | Self::Extract { of, .. } => *of = many(of),
            _ => {}
        }
        renamed
    }
}
