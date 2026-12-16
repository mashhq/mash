//! Topics: the group's chats grouped by the topic phrases their annotations
//! name, in levels from base topics of similar phrases up to a few broad
//! ones, each named by the annotation service. Built by annotation runs; a
//! derived cache, never exported.
use crate::history::analytics::QueryScope;
use serde::{Deserialize, Serialize};

/// What a run would do of topics, inside its estimate.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "TopicsEstimate")]
pub struct Estimate {
    /// Topic phrases the group's chats name now, and those not yet in a topic.
    pub phrases: u64,
    pub unplaced: u64,
    /// About how many phrases the chats this run annotates may add.
    pub expected: u64,
    /// Whether the run would group every phrase again: there are no topics
    /// yet, enough phrases wait to be placed, a topic lost its name to a
    /// forgotten chat, or how topics are built changed.
    pub rebuild: bool,
    /// At most how many topics it would name or group, the requests that
    /// takes and their estimated tokens, which the estimate's totals include.
    pub topics: u64,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Why topics cannot be grouped on this service, if they cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
}

/// Ask for the group's topics: those of the chats a scope selects on the
/// chosen machines, or of all its chats.
#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "TopicsRequest")]
pub struct Request {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<QueryScope>,
}

/// One topic with a selected chat under it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct Topic {
    pub id: String,
    /// 0 for a base topic; each level above groups the one below.
    pub level: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// Absent while the topic is unnamed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Selected chats with a phrase under it, and those phrases.
    pub chats: u64,
    pub phrases: u64,
}

/// How the group's topics stand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "TopicsStatus")]
pub struct Status {
    /// When they were last built (milliseconds since the epoch), and the
    /// model that named them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The group's topic phrases, and those waiting to be placed.
    pub phrases: u64,
    pub unplaced: u64,
    /// Whether the next annotation run would build them again.
    pub rebuild: bool,
    /// Why topics cannot be grouped on this service, if they cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
}

/// The topics, broadest first, and the subjects, most named first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "TopicList")]
pub struct Topics {
    pub status: Status,
    pub topics: Vec<Topic>,
    /// How the subjects stand, and the subjects.
    #[serde(default)]
    pub subject_status: Status,
    #[serde(default)]
    pub subjects: Vec<Subject>,
}

/// A choice's subject as a chat's annotation spelled it, and the subject it
/// was merged into, with its canonical name, once it was.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ChatSubject")]
pub struct ChatSubject {
    pub variant: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// A subject: the spellings of choices' subjects that name one thing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "Subject")]
pub struct Subject {
    pub id: String,
    /// Absent while it is unnamed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Selected chats naming it, how often, and its spellings.
    pub chats: u64,
    pub mentions: u64,
    pub variants: Vec<String>,
}

/// A topic on a chat's way up: its id, level and title.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "TopicStep")]
pub struct Step {
    pub id: String,
    pub level: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// One topic phrase of a chat, and where it was placed: the broadest topic
/// first, down to its base topic; empty while it waits to be placed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ChatTopic")]
pub struct ChatTopic {
    pub phrase: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<Step>,
}
