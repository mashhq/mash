//! A run of the annotator: where it is, what it spent and why it stopped,
//! the group's run status with this month's spend, and what estimates of
//! model work count on.
use super::Annotator;
use serde::{Deserialize, Serialize};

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
    /// How far past an approved estimate the group's model work may spend,
    /// in percent, when it may annotate; other estimated model work, such
    /// as a question's, stops there too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_margin_percent: Option<u32>,
    /// Output tokens per request, reasoning included, that the group's ten
    /// latest runs with the annotation model got back within 90 days: what
    /// an estimate with that model counts on where it is more than a reply
    /// and its reasoning limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibration: Option<Calibration>,
}

/// What earlier requests to one model measured.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "AnnotationCalibration")]
pub struct Calibration {
    pub model: String,
    pub output_per_request: u64,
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
