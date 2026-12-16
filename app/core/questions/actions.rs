//! What an agent may ask of the question ladder through the shared core:
//! answer a question by its own plan, save a question's method at the
//! person's request, list or delete saved questions, list the recurring
//! costly shapes, and note that an answer was wrong.
use super::answer::Answer;
use super::plan::Plan;
use super::saved::{self, SavedMethod};
use super::shapes::{self, Recurring};
use super::{Asked, Reader, Request};
use crate::AppError;
use crate::config::ResolvedConfig;
use crate::shared::protocol::questions::Surface;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Ask(Box<Request>),
    Save {
        question: String,
        plan: Box<Plan>,
    },
    Saved,
    Delete {
        id: String,
    },
    Recurring,
    Wrong {
        question: String,
        plan: Box<Plan>,
        note: Option<String>,
    },
}

impl Action {
    /// Whether it changes anything kept: saving or deleting a question.
    pub const fn writes(&self) -> bool {
        matches!(self, Self::Save { .. } | Self::Delete { .. })
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Outcome {
    Answer(Box<Answer>),
    Saved(Box<SavedMethod>),
    Listed { questions: Vec<SavedMethod> },
    Recurring { shapes: Vec<Recurring> },
    Noted { noted: bool },
}

/// Run an agent's request; the agent reads what the steps found.
pub async fn execute(configuration: &ResolvedConfig, action: Action) -> Result<Outcome, AppError> {
    Ok(match action {
        Action::Ask(request) => Outcome::Answer(Box::new(
            super::answer(
                configuration,
                *request,
                &Reader::Caller,
                Asked {
                    surface: Surface::Agent,
                    kept_at: None,
                },
            )
            .await?,
        )),
        Action::Save { question, plan } => Outcome::Saved(Box::new(
            saved::save(configuration, &question, &plan, saved::SavedBy::Agent).await?,
        )),
        Action::Saved => Outcome::Listed {
            questions: saved::list(configuration).await?,
        },
        Action::Delete { id } => {
            saved::delete(configuration, &id).await?;
            Outcome::Listed {
                questions: saved::list(configuration).await?,
            }
        }
        Action::Recurring => Outcome::Recurring {
            shapes: shapes::recurring(configuration).await?,
        },
        Action::Wrong {
            question,
            plan,
            note,
        } => {
            shapes::wrong(configuration, &question, &plan, note, Surface::Agent).await?;
            Outcome::Noted { noted: true }
        }
    })
}
