//! Reusable question wording, saved only at the person's request.
use crate::AppError;
use crate::config::ResolvedConfig;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(crate) enum Action {
    List,
    Save { question: Box<SavedQuestion> },
    Delete { id: String },
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Questions {
    questions: Vec<SavedQuestion>,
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
    pub format_version: u32,
    pub id: String,
    /// The phrasings that name it, as asked.
    pub phrasings: Vec<String>,
    pub saved_at: String,
    pub saved_by: SavedBy,
}

/// The words of a question as compared: lowercase, single spaces, without
/// trailing punctuation.
fn phrasing_digest(question: &str) -> String {
    let normal = question
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let normal = normal.trim_end_matches(['?', '.', '!', ' ']);
    blake3::hash(normal.as_bytes()).to_hex().to_string()
}

async fn ask(
    configuration: &ResolvedConfig,
    action: Action,
) -> Result<Vec<SavedQuestion>, AppError> {
    Ok(
        crate::core::insights::saved_questions(configuration, action)
            .await?
            .questions,
    )
}

/// Every saved question, newest first.
pub async fn list(configuration: &ResolvedConfig) -> Result<Vec<SavedQuestion>, AppError> {
    ask(configuration, Action::List).await
}

/// Save wording; the runtime reuses an existing entry with the same wording.
pub async fn save(
    configuration: &ResolvedConfig,
    question: &str,
    by: SavedBy,
) -> Result<SavedQuestion, AppError> {
    let question = question.trim();
    if question.is_empty() || question.chars().count() > 500 {
        return Err(AppError::usage("Write a question of 1 to 500 characters."));
    }
    let id = phrasing_digest(question)[..32].to_owned();
    let question = SavedQuestion {
        format_version: 1,
        id,
        phrasings: vec![question.to_owned()],
        saved_at: jiff::Timestamp::now()
            .round(jiff::Unit::Second)
            .unwrap_or_else(|_| jiff::Timestamp::now())
            .to_string(),
        saved_by: by,
    };
    ask(
        configuration,
        Action::Save {
            question: Box::new(question),
        },
    )
    .await?
    .into_iter()
    .next()
    .ok_or_else(|| AppError::internal("the question was not saved"))
}

pub async fn delete(configuration: &ResolvedConfig, id: &str) -> Result<(), AppError> {
    if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(AppError::usage("name a saved question by its id"));
    }
    ask(configuration, Action::Delete { id: id.to_owned() }).await?;
    Ok(())
}
