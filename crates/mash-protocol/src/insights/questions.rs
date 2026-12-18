//! Saved question wording. Retired execution plans are never adopted.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    List,
    Save { question: Box<SavedQuestion> },
    Delete { id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Questions {
    pub questions: Vec<SavedQuestion>,
}

/// Who saved a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "SavedQuestionBy")]
pub enum SavedBy {
    Person,
    Agent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "SavedQuestion")]
pub struct SavedQuestion {
    #[serde(default = "version")]
    pub format_version: u32,
    pub id: String,
    /// The phrasings that name it, as asked.
    pub phrasings: Vec<String>,
    pub saved_at: String,
    pub saved_by: SavedBy,
}

fn version() -> u32 {
    1
}
