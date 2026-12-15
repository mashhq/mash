//! Chapter notes, the first layer of an annotation: for each chapter of a
//! chat, a few summary sentences, its friction moments and the person's
//! choices, each citing a message of that chapter with the words of it that
//! show the item. The chat's annotation is written over them.
use super::{ChoiceKind, Speaker};
use serde::{Deserialize, Serialize};

/// Summary sentences one chapter's note holds.
pub const NOTE_SENTENCES: (usize, usize) = (1, 4);
/// Friction moments one chapter's note may name.
pub const NOTE_FRICTION: usize = 3;
/// Choices one chapter's note may name.
pub const NOTE_CHOICES: usize = 4;
/// Sentences a chat's summary holds, and its characters at most.
pub const SUMMARY_SENTENCES: (usize, usize) = (1, 4);
pub const SUMMARY_CHARACTERS: usize = 600;

/// One sentence of a chat's summary, with the items of its chapters' notes
/// it rests on (`<chapter's first message>#<ordinal>`), and through them
/// messages: a summary is cited like every other claim.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SummarySentence {
    pub statement: String,
    pub sources: Vec<String>,
}

/// Characters of one chapter's dialogue read for its note: about four
/// thousand tokens, the person's lines first.
pub const CHAPTER_BUDGET: usize = 16_000;

/// What an item of a note says.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "ChapterNoteKind")]
pub enum ItemKind {
    /// A sentence of the chapter's summary.
    Sentence,
    Friction,
    Choice {
        choice: ChoiceKind,
        subject: String,
    },
}

impl ItemKind {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Sentence => "sentence",
            Self::Friction => "friction",
            Self::Choice { .. } => "choice",
        }
    }

    /// The item a stored row holds, if this build knows its words.
    pub fn from_row(kind: &str, value: Option<&str>, subject: Option<&str>) -> Option<Self> {
        Some(match kind {
            "sentence" => Self::Sentence,
            "friction" => Self::Friction,
            "choice" => Self::Choice {
                choice: ChoiceKind::parse(value?)?,
                subject: subject?.to_owned(),
            },
            _ => return None,
        })
    }
}

/// One item of a chapter's note.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ChapterNoteItem")]
pub struct NoteItem {
    #[serde(flatten)]
    pub kind: ItemKind,
    pub statement: String,
    /// The cited message, who wrote it, and the words of it that show this.
    pub message_id: String,
    pub by: Speaker,
    pub quote: String,
}

/// One chapter's note, for the chapter as it was when written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "ChapterNote")]
pub struct ChapterNote {
    /// The chapter's first message, last ordinal and size when read.
    pub message_id: String,
    pub last_ordinal: i64,
    pub messages: i64,
    pub items: Vec<NoteItem>,
}

impl ChapterNote {
    /// How a claim of the chat's annotation names one of these items.
    pub fn item_id(&self, ordinal: usize) -> String {
        item_id(&self.message_id, ordinal)
    }
}

/// How a claim names item `ordinal` of the note of the chapter that starts
/// at `chapter`.
pub fn item_id(chapter: &str, ordinal: usize) -> String {
    format!("{chapter}#{ordinal}")
}
