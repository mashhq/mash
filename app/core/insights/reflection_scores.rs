//! What a decision service is asked and what it answers when Mashy writes a
//! month with one: the period's candidate prompts, and its scores for them,
//! mirrored from `insights/src/mash/insights/reflection/writeup_models.py`.
use super::{DecisionService, MessageRef, Period};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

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
    #[serde(default)]
    pub scope: Option<super::super::documents::Scope>,
    pub period: Period,
    pub pushback: Pushback,
}

/// Ask for a period's candidate prompts, at most `limit` of them.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Prompts {
    #[serde(default)]
    pub nodes: Option<Vec<String>>,
    #[serde(default)]
    pub scope: Option<super::super::documents::Scope>,
    #[serde(default)]
    pub expected_source_revision: Option<String>,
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
