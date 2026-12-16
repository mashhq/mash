//! Saved questions: methods, never answers. A saved question is a checked
//! plan's steps with the phrasings that name it, kept in the Insights
//! runtime's report storage. A question whose words match a saved
//! phrasing runs that method with only its slots (period, projects,
//! agents, machines, chats) filled, and its answer says so; a plan that
//! changes a measure, grouping or step is a new method and says nothing
//! of a saved one. Nothing is saved but at the person's request, and
//! nothing about the person is kept: the method runs again over history
//! as it is.
use super::plan::{Plan, Step};
use crate::AppError;
use crate::config::ResolvedConfig;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(crate) enum Action {
    List,
    Save { method: Box<SavedMethod> },
    Delete { id: String },
    Find { phrasing_digest: String },
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Methods {
    methods: Vec<SavedMethod>,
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
pub struct SavedMethod {
    pub format_version: u32,
    pub id: String,
    /// The phrasings that name it, as asked.
    pub phrasings: Vec<String>,
    pub phrasing_digests: Vec<String>,
    pub interpretation: String,
    pub steps: Vec<Step>,
    pub shape: String,
    pub saved_at: String,
    pub saved_by: SavedBy,
}

/// The words of a question as compared: lowercase, single spaces, without
/// trailing punctuation.
pub(super) fn phrasing_digest(question: &str) -> String {
    let normal = question
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let normal = normal.trim_end_matches(['?', '.', '!', ' ']);
    blake3::hash(normal.as_bytes()).to_hex().to_string()
}

async fn ask(configuration: &ResolvedConfig, action: Action) -> Result<Vec<SavedMethod>, AppError> {
    Ok(
        crate::core::insights::question_methods(configuration, action)
            .await?
            .methods,
    )
}

/// Every saved question, newest first.
pub async fn list(configuration: &ResolvedConfig) -> Result<Vec<SavedMethod>, AppError> {
    ask(configuration, Action::List).await
}

/// The saved question one of whose phrasings `question` is, if any.
pub(super) async fn matching(
    configuration: &ResolvedConfig,
    question: &str,
) -> Option<(SavedMethod, String)> {
    let digest = phrasing_digest(question);
    let found = ask(
        configuration,
        Action::Find {
            phrasing_digest: digest.clone(),
        },
    )
    .await
    .ok()?
    .into_iter()
    .next()?;
    let phrasing = found
        .phrasing_digests
        .iter()
        .position(|held| *held == digest)
        .and_then(|at| found.phrasings.get(at).cloned())
        .unwrap_or_else(|| question.to_owned());
    Some((found, phrasing))
}

/// Save `plan`'s method under `question`; a method of the same shape
/// gains the phrasing instead.
pub async fn save(
    configuration: &ResolvedConfig,
    question: &str,
    plan: &Plan,
    by: SavedBy,
) -> Result<SavedMethod, AppError> {
    plan.validate()?;
    if plan.steps.is_empty() {
        return Err(AppError::usage(
            "only a question answered by its own steps can be saved",
        ));
    }
    let id = blake3::hash(format!("{}\n{}", plan.shape(), phrasing_digest(question)).as_bytes())
        .to_hex()[..32]
        .to_string();
    let method = SavedMethod {
        format_version: 1,
        id,
        phrasings: vec![question.trim().chars().take(super::MAX_QUESTION).collect()],
        phrasing_digests: vec![phrasing_digest(question)],
        interpretation: plan.interpretation.clone(),
        steps: plan.steps.clone(),
        shape: plan.shape(),
        saved_at: jiff::Timestamp::now()
            .round(jiff::Unit::Second)
            .unwrap_or_else(|_| jiff::Timestamp::now())
            .to_string(),
        saved_by: by,
    };
    ask(
        configuration,
        Action::Save {
            method: Box::new(method),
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

/// The saved questions a planner may use: id, phrasings, interpretation.
pub(super) async fn offered(configuration: &ResolvedConfig) -> Vec<(String, Vec<String>, String)> {
    list(configuration)
        .await
        .unwrap_or_default()
        .into_iter()
        .take(40)
        .map(|method| (method.id, method.phrasings, method.interpretation))
        .collect()
}

/// A saved method, by id.
pub(super) async fn by_id(
    configuration: &ResolvedConfig,
    id: &str,
) -> Result<SavedMethod, AppError> {
    list(configuration)
        .await?
        .into_iter()
        .find(|method| method.id == id)
        .ok_or_else(|| AppError::usage(format!("no saved question has the id {id}")))
}
