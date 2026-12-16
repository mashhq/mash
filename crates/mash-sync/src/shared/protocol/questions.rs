//! A question answered by a plan of steps, as the asking machine reports it
//! to the service's usage log: the plan's shape (its steps' methods, with
//! no slot values, wording or question text), what each step found, how
//! long it took and what models cost. Ranking shapes by repeats, cost and
//! rung shows which questions are asked again and again at a high rung,
//! for a person to save or a developer to turn into a stored field. The
//! question's words are kept only when the person says an answer is wrong.
use crate::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Steps reported.
pub const MAX_STEPS: usize = 10;
/// Characters of a question, interpretation or note in feedback.
pub const MAX_TEXT: usize = 500;
/// Bytes of a plan in feedback.
pub const MAX_PLAN: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionLog {
    /// The plan's shape: a digest of its steps' methods.
    pub shape: String,
    /// Where it was asked: a report section, Mashy or an agent.
    pub surface: Surface,
    /// Who wrote the plan.
    pub planned_by: Planner,
    pub outcome: Outcome,
    /// The highest rung its steps stood on.
    pub top_rung: u8,
    pub steps: Vec<LoggedStep>,
    pub elapsed_ms: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Model requests sent.
    pub requests: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// Pieces no step could express, in a few words each; a recurring gap
    /// is a candidate for a new measure.
    #[serde(default)]
    pub not_modelled: Vec<String>,
    /// The chats the answer cites, at most 50, so forgetting one removes
    /// the event.
    #[serde(default)]
    pub chats: Vec<LoggedChat>,
}

/// The person said an answer is wrong: kept, with the question's words,
/// as a candidate for the evaluation's question bank.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionFeedback")]
pub struct Feedback {
    pub question: String,
    pub interpretation: String,
    pub shape: String,
    /// The plan that ran, as JSON.
    pub plan: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub surface: Surface,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionLoggedChat")]
pub struct LoggedChat {
    /// The machine that holds it.
    pub node: String,
    pub chat_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionSurface")]
pub enum Surface {
    Report,
    Mashy,
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionLogPlanner")]
pub enum Planner {
    /// The calling agent brought the plan.
    Caller,
    /// The configured model wrote it.
    Model,
    /// A report section kept it from an earlier run.
    Kept,
    /// A saved question's method ran with only its slots filled.
    Saved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionLogOutcome")]
pub enum Outcome {
    Answered,
    /// Waiting for the person to approve reading chats.
    Waiting,
    /// Asked the person which reading they meant.
    Clarify,
    /// Said what history does not record.
    Unanswerable,
    /// No plan, or no answer, passed Mash's checks.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionLoggedStep")]
pub struct LoggedStep {
    pub method: String,
    pub rung: u8,
    pub state: String,
    pub items: u64,
    pub figures: u64,
    pub chats: u64,
    pub elapsed_ms: u64,
    pub proxy: bool,
}

fn digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl QuestionLog {
    pub fn validate(&self) -> Result<(), AppError> {
        if !digest(&self.shape)
            || self.steps.len() > MAX_STEPS
            || self.top_rung > 5
            || self.chats.len() > 50
            || self.not_modelled.len() > 5
            || self
                .not_modelled
                .iter()
                .any(|gap| gap.chars().count() > 200)
            || self
                .steps
                .iter()
                .any(|step| step.rung > 5 || step.method.len() > 32 || step.state.len() > 16)
            || self
                .cost_usd
                .is_some_and(|cost| !cost.is_finite() || cost < 0.0)
        {
            return Err(AppError::usage(
                "a question log holds a shape digest, at most 10 steps, 5 gaps and 50 chats",
            ));
        }
        Ok(())
    }
}

impl Feedback {
    pub fn validate(&self) -> Result<(), AppError> {
        let short = |text: &str| (1..=MAX_TEXT).contains(&text.trim().chars().count());
        if !short(&self.question)
            || !short(&self.interpretation)
            || !digest(&self.shape)
            || self.plan.len() > MAX_PLAN
            || self.note.as_deref().is_some_and(|note| !short(note))
        {
            return Err(AppError::usage(
                "feedback names a question and interpretation of 1 to 500 characters, a shape and a plan of at most 64 KiB",
            ));
        }
        Ok(())
    }
}
