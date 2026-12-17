//! A chat's chapters as the service reports them: the places it moved on.
use serde::{Deserialize, Serialize};

mod names;
pub use names::{
    ChapterName, ChapterNames, DESCRIPTION, SUMMARY, TITLE, check_names, check_text, check_wording,
    outline_digest,
};

/// Ask for one chat's chapters.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ChaptersRequest")]
pub struct Chapters {
    pub node_id: String,
    pub chat_id: String,
}

/// The places a chat moved on. Not a table of contents: about half of the
/// places a careful reader would mark are found, and nearly every one found
/// is one such a reader marks too. Empty for a chat under twelve turns, or
/// one whose conversation never clearly moved on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ChatChapters {
    pub chat_id: String,
    pub unit: ChapterUnit,
    pub basis: ChapterBasis,
    /// Why the chapters may be fewer than usual, such as search vectors not
    /// being available for this chat yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    /// A one-paragraph summary of the chat that a model wrote when the
    /// person pressed Summarize, while every chapter is still the one it was
    /// written for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
}

/// What a chat's chapters divide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ChapterUnit {
    /// The person's turns.
    Turns,
    /// The agent's messages, in a chat that is one or two long agent runs.
    Messages,
}

/// What the chapters were found from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ChapterBasis {
    /// Long pauses and changes in meaning, read from the search index's
    /// stored message vectors.
    Similarity,
    /// Long pauses only: the chat's vectors were not available.
    Pauses,
}

/// What started a chapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ChapterBoundary {
    /// The chat's start.
    Start,
    /// The person came back after four hours or more.
    Pause,
    /// The conversation's subject moved.
    Shift,
}

/// One chapter: a run of the chat's messages in order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct Chapter {
    /// Its first message, where reading it starts.
    pub message_id: String,
    pub first_ordinal: i64,
    pub last_ordinal: i64,
    /// Messages it holds.
    pub messages: u64,
    /// Turns it holds, when the chapters divide turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<u64>,
    /// When its first message was written, in milliseconds since the epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    pub boundary: ChapterBoundary,
    /// The first substantive request the person typed in it, masked and cut
    /// short: a quote of what they asked, not a name for the chapter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening: Option<String>,
    /// A short name a model wrote for it when the person pressed Summarize,
    /// kept while the chapter has the same boundaries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// One line on what happened in it, written with its title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}
