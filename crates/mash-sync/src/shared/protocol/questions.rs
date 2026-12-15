//! A question a person or agent asked of their history, as the asking
//! machine reports it to the service's usage log once it is answered: its
//! plan's steps, what each found, how long it took and what models cost.
//! The log keeps it beside the other reads, so a question asked again and
//! again at a high rung can be turned into a stored field later.
use crate::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Characters of the question kept.
pub const MAX_QUESTION: usize = 500;
/// Steps reported.
pub const MAX_STEPS: usize = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestionLog {
    pub question: String,
    /// Where it was asked: a report section, Mashy or an agent.
    pub surface: Surface,
    /// Who wrote the plan.
    pub planned_by: Planner,
    pub outcome: Outcome,
    pub steps: Vec<LoggedStep>,
    pub elapsed_ms: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Model requests sent.
    pub requests: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// The chats the answer cites, at most 50, so forgetting one removes
    /// the event.
    #[serde(default)]
    pub chats: Vec<LoggedChat>,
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
#[schemars(rename = "QuestionPlanner")]
pub enum Planner {
    /// The calling agent brought the plan.
    Caller,
    /// The configured model wrote it.
    Model,
    /// A report section kept it from an earlier run.
    Kept,
    /// A kept answer was reused; nothing ran.
    Reused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "QuestionOutcome")]
pub enum Outcome {
    Answered,
    /// Waiting for the person to approve reading chats.
    Waiting,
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

impl QuestionLog {
    pub fn validate(&self) -> Result<(), AppError> {
        let words = self.question.trim().chars().count();
        if words == 0
            || words > MAX_QUESTION
            || self.steps.len() > MAX_STEPS
            || self.chats.len() > 50
            || self
                .steps
                .iter()
                .any(|step| step.rung > 5 || step.method.len() > 32 || step.state.len() > 16)
            || self
                .cost_usd
                .is_some_and(|cost| !cost.is_finite() || cost < 0.0)
        {
            return Err(AppError::usage(
                "a question log holds a question of 1 to 500 characters, at most 8 steps and 50 chats",
            ));
        }
        Ok(())
    }
}
