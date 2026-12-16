//! A question's plan: how the question was understood, whether it can be
//! answered as asked, and the evidence it needs, each piece from the
//! cheapest rung of the ladder that can supply it. A plan is data, written
//! by the calling agent or by the configured model and checked in code
//! (`checks.rs`) against the fixed set of steps (`methods.rs`) before
//! anything runs: it names lookups, operators and words, never SQL, except
//! for a labelled `sql` step that is shown with its answer.
//!
//! The ladder, cheapest first: 0 saved memory (a saved method is run
//! whole); 1 lookups and measures over the analytical views, stored notes
//! included (1b, model-written SQL, is labelled); 2 classical operators on
//! what was found (filtering chat sets, grouping and naming phrases,
//! ordered steps); 3 a model extracting cited claims from what was found;
//! 4 a model reading chats, after the person approved a budget; 5 what
//! history does not record. The answer is one reduce over the claims,
//! counts and items, which may only combine what it was given.
pub use super::checks::{MAX_READ_CHATS, MAX_WORDS};
pub use super::methods::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Steps in one plan.
pub const MAX_STEPS: usize = 10;
/// Alternative readings, nearest answerable questions and subqueries.
pub const MAX_ALTERNATIVES: usize = 3;
pub const MAX_SUBQUERIES: usize = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionPlan")]
pub struct Plan {
    /// One sentence saying what will be counted or read to answer the
    /// question, in the person's terms.
    pub interpretation: String,
    pub outcome: Outcome,
    /// Narrowing of the scope the question names: dates, projects, agents,
    /// machines. Mash resolves each name against the history's own values.
    #[serde(default)]
    pub slots: Slots,
    /// The saved method this question is, by id, run with only its slots
    /// filled; its steps are the saved ones, so `steps` stays empty.
    #[serde(default)]
    pub saved: Option<String>,
    /// The evidence, cheapest first; empty when the question is not
    /// answerable or a saved method is used.
    pub steps: Vec<Step>,
    /// Other readings of the question, each a whole plan of its own.
    #[serde(default)]
    pub alternatives: Vec<Alternative>,
    /// Pieces of the question no step can express, each in a few words.
    #[serde(default)]
    pub not_modelled: Vec<String>,
    /// Up to five short rephrasings of the question, used to search for
    /// candidate chapters when chats are read.
    #[serde(default)]
    pub subqueries: Vec<String>,
    /// When unanswerable: why, in a sentence.
    #[serde(default)]
    pub reason: Option<String>,
    /// When unanswerable: up to three nearest questions Mash can answer.
    #[serde(default)]
    pub nearest: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionOutcome")]
pub enum Outcome {
    /// Answer the stated interpretation; alternatives are offered as re-asks.
    Answer,
    /// The readings differ enough in method or cost to ask first.
    Clarify,
    /// History cannot answer it: say why and offer nearer questions.
    Unanswerable,
}

/// Another reading of the question, with its own plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionAlternative")]
pub struct Alternative {
    pub interpretation: String,
    #[serde(default)]
    pub slots: Slots,
    pub steps: Vec<Step>,
}

/// The typed parameters a question, or a saved method, is run with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionSlots")]
pub struct Slots {
    /// The first day, YYYY-MM-DD in the person's time zone.
    #[serde(default)]
    pub since: Option<String>,
    /// The last day, included.
    #[serde(default)]
    pub until: Option<String>,
    /// Project names or addresses as the person said them.
    #[serde(default)]
    pub projects: Vec<String>,
    /// Agent names as the person said them.
    #[serde(default)]
    pub agents: Vec<String>,
    /// Machine names as the person said them.
    #[serde(default)]
    pub machines: Vec<String>,
}

impl Slots {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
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

impl Plan {
    /// A plan that answers with these steps, for tests and examples.
    pub fn answering(interpretation: &str, steps: Vec<Step>) -> Self {
        Self {
            interpretation: interpretation.into(),
            outcome: Outcome::Answer,
            slots: Slots::default(),
            saved: None,
            steps,
            alternatives: Vec::new(),
            not_modelled: Vec::new(),
            subqueries: Vec::new(),
            reason: None,
            nearest: Vec::new(),
        }
    }

    /// The plan an alternative reading runs as.
    pub fn alternative(&self, index: usize) -> Option<Self> {
        let chosen = self.alternatives.get(index)?;
        Some(Self {
            interpretation: chosen.interpretation.clone(),
            slots: chosen.slots.clone(),
            steps: chosen.steps.clone(),
            subqueries: self.subqueries.clone(),
            ..Self::answering("", Vec::new())
        })
    }

    /// Whether a step reads chats with a model, which needs approval.
    pub fn reads_chats(&self) -> bool {
        self.steps.iter().any(|step| step.method.rung() == 4)
    }

    /// The highest rung `steps` stand on, `unrecorded` aside.
    pub fn top_rung(steps: &[Step]) -> u8 {
        steps
            .iter()
            .map(|step| step.method.rung())
            .filter(|rung| *rung < 5)
            .max()
            .unwrap_or(0)
    }

    /// A digest of the whole plan, which an approval names.
    pub fn digest(&self) -> String {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        blake3::hash(&bytes).to_hex().to_string()
    }

    /// The plan's shape: its steps' methods with step names replaced by
    /// their positions, and nothing else. Slot values, wording and the
    /// question itself are left out, so the same method asked again over
    /// another period or project has the same shape.
    pub fn shape(&self) -> String {
        shape_of(&self.steps)
    }
}

/// The shape of `steps`; see [`Plan::shape`].
pub fn shape_of(steps: &[Step]) -> String {
    let names: Vec<&str> = steps.iter().map(|step| step.id.as_str()).collect();
    let position = |name: &str| {
        names
            .iter()
            .position(|known| *known == name)
            .map_or_else(|| name.to_owned(), |at| format!("#{at}"))
    };
    let methods: Vec<Method> = steps
        .iter()
        .map(|step| step.method.renamed(&position))
        .collect();
    let bytes = serde_json::to_vec(&methods).unwrap_or_default();
    blake3::hash(&bytes).to_hex().to_string()
}

pub(super) fn valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && id.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}
