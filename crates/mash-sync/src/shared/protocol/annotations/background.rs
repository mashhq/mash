//! Background annotation: the service keeping a group's chapter notes and
//! chat annotations current as chats go quiet, when the group's
//! configuration opted in with daily and monthly spend limits. The person
//! approves each version (annotator, model and prompt) after its estimate,
//! pauses and resumes it, and leaves projects, agents and chats out; the
//! service pauses it by itself after a failure every request would meet.
use super::Run;
use serde::{Deserialize, Serialize};

/// Where background annotation stands for a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "BackgroundAnnotationState")]
pub enum State {
    /// The group's configuration does not opt in, or the key is not set.
    Off,
    /// Waiting for the person to approve this version after its estimate.
    Unapproved,
    /// Paused by the person, or by the service with the reason given.
    Paused,
    /// The day's or month's spend reached its limit; it goes on at
    /// `resumes_at`.
    Limited,
    /// Sending chats now.
    Working,
    /// Nothing quiet is left to annotate.
    Waiting,
}

/// Who paused it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "BackgroundAnnotationPausedBy")]
pub enum PausedBy {
    Person,
    /// The model service refused in a way every request would meet: a key,
    /// credit, a rate limit, or several chats in a row failing.
    Service,
}

impl PausedBy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Service => "service",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "person" => Some(Self::Person),
            "service" => Some(Self::Service),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "BackgroundAnnotationPause")]
pub struct Pause {
    pub by: PausedBy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Milliseconds since the epoch.
    pub at: i64,
}

/// The version the person approved: the annotator's, with the model and
/// prompt it sends.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "BackgroundAnnotationApproval")]
pub struct Approval {
    pub annotator_version: u32,
    pub model: String,
    pub prompt_digest: String,
    /// Milliseconds since the epoch.
    pub at: i64,
}

/// What the person left out of annotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AnnotationExclusionKind")]
pub enum ExclusionKind {
    /// A project, by its key as the projects list gives it.
    Project,
    /// An agent, by its name as chats record it (`claude-code`, `codex`, ...).
    Agent,
    /// One chat, with the machine that holds it.
    Chat,
}

impl ExclusionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Agent => "agent",
            Self::Chat => "chat",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "project" => Some(Self::Project),
            "agent" => Some(Self::Agent),
            "chat" => Some(Self::Chat),
            _ => None,
        }
    }
}

/// One exclusion. Nothing it names is sent to the model service, by the
/// background work or by a run, and coverage reads it as excluded.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotationExclusion")]
pub struct Exclusion {
    pub kind: ExclusionKind,
    /// A chat's machine; left out for a project or an agent.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub node_id: String,
    /// The project's key, the agent's name or the chat's ID.
    pub value: String,
    /// A label to show: the project's name or the chat's title, when the
    /// service knows it. Ignored in a change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Spend in a calendar day or month (UTC) against its limit.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "BackgroundAnnotationSpend")]
pub struct Spend {
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Dollars: what the service charged where it reported it, else the
    /// tokens at its listed prices; `cost_estimated` says whether any is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    #[serde(default)]
    pub cost_estimated: bool,
    /// The token limit, and the dollar limit when one is set.
    pub limit: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_limit_usd: Option<f64>,
}

impl Spend {
    pub const fn used(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }

    /// Whether it reached its token limit, or its dollar limit.
    pub fn reached(&self) -> bool {
        self.used() >= self.limit
            || self
                .cost_limit_usd
                .is_some_and(|limit| self.cost_usd.unwrap_or(0.0) >= limit)
    }
}

/// A chat being annotated now.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "BackgroundAnnotationChat")]
pub struct Sending {
    pub node_id: String,
    pub chat_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Milliseconds since the epoch.
    pub since: i64,
}

/// The group's background annotation as it stands.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "BackgroundAnnotation")]
pub struct Status {
    pub state: State,
    /// The model service's host, the model and the annotator version the
    /// service sends with now, when the group opted in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub annotator_version: u32,
    /// Minutes a chat must be quiet before it is annotated.
    pub idle_minutes: u32,
    /// The version the person approved, which may be an earlier one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<Approval>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<Pause>,
    /// When a reached limit lets it go on (milliseconds since the epoch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumes_at: Option<i64>,
    /// The chats being annotated now.
    #[serde(default)]
    pub sending: Vec<Sending>,
    /// Quiet chats left to annotate, and chats that will be once quiet.
    pub ready: u64,
    pub active: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub today: Option<Spend>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<Spend>,
    /// The latest background run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Run>,
    #[serde(default)]
    pub exclusions: Vec<Exclusion>,
}

/// What keeping the group's chats annotated would send and cost: every
/// chat without a current annotation of this version, at its current size.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "BackgroundAnnotationEstimate")]
pub struct Estimate {
    /// Approving gives it back; refused once the version or limits differ.
    pub token: String,
    pub annotator_version: u32,
    pub model: String,
    pub service: String,
    /// Chats to annotate now and once they are quiet; those measured for
    /// the estimate (the newest, when there are many).
    pub chats: u64,
    pub measured: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    pub daily_token_limit: u64,
    pub monthly_token_limit: u64,
    pub idle_minutes: u32,
    /// Days of the daily limit the chats would take.
    pub days: u64,
}

/// A decision of the person's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "BackgroundAnnotationChange")]
pub enum Change {
    /// Approve this version against its estimate's token, and go on.
    Approve {
        token: String,
    },
    /// Send no more chats until resumed; chats in flight finish.
    Pause {},
    Resume {},
    /// Leave a project, agent or chat out.
    Exclude {
        exclusion: Exclusion,
    },
    /// Take an exclusion back.
    Include {
        exclusion: Exclusion,
    },
}

/// Ask for the group's background annotation or its estimate.
#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "BackgroundAnnotationRequest")]
pub struct Request {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_typed_and_nothing_else_is_taken() {
        let change: Change = serde_json::from_str(
            r#"{"action":"exclude","exclusion":{"kind":"chat","node_id":"laptop","value":"c"}}"#,
        )
        .unwrap();
        assert!(matches!(change, Change::Exclude { .. }));
        assert_eq!(
            serde_json::from_str::<Change>(r#"{"action":"pause"}"#).unwrap(),
            Change::Pause {}
        );
        for refused in [
            r#"{"action":"pause","reason":"x"}"#,
            r#"{"action":"approve"}"#,
            r#"{"action":"exclude","exclusion":{"kind":"folder","value":"x"}}"#,
            r#"{"action":"run","command":"x"}"#,
        ] {
            assert!(
                serde_json::from_str::<Change>(refused).is_err(),
                "{refused}"
            );
        }
        for kind in [
            ExclusionKind::Project,
            ExclusionKind::Agent,
            ExclusionKind::Chat,
        ] {
            assert_eq!(ExclusionKind::parse(kind.as_str()), Some(kind));
        }
    }
}
