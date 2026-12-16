//! The question log: each question reported to the service's usage log by
//! its plan's shape, steps, time and cost, never its words. Shapes asked
//! again are offered for saving; recurring, costly shapes at high rungs
//! are listed for a developer to turn into a stored measure or annotation
//! facet. Nothing is saved or changed by itself. The person's "this answer
//! is wrong" keeps the question for the evaluation's bank.
use super::answer::{Answer, HeaderState};
use super::lookups::text;
use crate::AppError;
use crate::config::ResolvedConfig;
use crate::shared::protocol::questions::{
    Feedback, LoggedChat, LoggedStep, Outcome, Planner, QuestionLog, Surface,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Logged questions read to rank shapes.
const READ: u32 = 5_000;
/// Times a shape is asked before saving it is offered.
const OFFER_AFTER: u64 = 2;

/// Report the question; a failure to log is not the question's failure.
pub(super) async fn log(
    configuration: &ResolvedConfig,
    answer: &Answer,
    surface: Surface,
    planned_by: Planner,
) {
    let Ok(server) = crate::core::required_shared(configuration) else {
        return;
    };
    let mut chats: Vec<LoggedChat> = answer
        .parts
        .iter()
        .flat_map(|part| &part.citations)
        .filter_map(|citation| {
            Some(LoggedChat {
                node: citation.node.clone()?,
                chat_id: citation.chat_id.clone()?,
            })
        })
        .collect();
    chats.sort_by(|a, b| (&a.node, &a.chat_id).cmp(&(&b.node, &b.chat_id)));
    chats.dedup();
    chats.truncate(50);
    let outcome = match answer.header.state {
        HeaderState::Answered => Outcome::Answered,
        HeaderState::Waiting => Outcome::Waiting,
        HeaderState::Clarify => Outcome::Clarify,
        HeaderState::Unanswerable => Outcome::Unanswerable,
    };
    let record = QuestionLog {
        shape: answer.plan.shape(),
        surface,
        planned_by,
        outcome,
        top_rung: super::plan::Plan::top_rung(&answer.plan.steps),
        steps: answer
            .steps
            .iter()
            .map(|step| LoggedStep {
                method: step.method.clone(),
                rung: step.rung,
                state: format!("{:?}", step.state).to_lowercase(),
                items: step.items.len() as u64,
                figures: step.figures.len() as u64,
                chats: step.chats,
                elapsed_ms: step.elapsed_ms,
                proxy: step.proxy.is_some(),
            })
            .collect(),
        elapsed_ms: answer.elapsed_ms,
        input_tokens: answer.spend.input_tokens,
        output_tokens: answer.spend.output_tokens,
        requests: answer.spend.requests,
        cost_usd: answer.spend.cost_usd,
        not_modelled: answer
            .plan
            .not_modelled
            .iter()
            .take(5)
            .map(|gap| gap.chars().take(200).collect())
            .collect(),
        chats,
    };
    if let Err(error) = crate::shared::client::log_question(server, &record).await {
        tracing::debug!(error = %error.error.message, "the question was not logged");
    }
}

/// Report a question no plan or answer passed the checks for.
pub(super) async fn failed(
    configuration: &ResolvedConfig,
    surface: Surface,
    planned_by: Planner,
    elapsed_ms: u64,
) {
    let Ok(server) = crate::core::required_shared(configuration) else {
        return;
    };
    let record = QuestionLog {
        shape: blake3::hash(b"failed").to_hex().to_string(),
        surface,
        planned_by,
        outcome: Outcome::Failed,
        top_rung: 0,
        steps: Vec::new(),
        elapsed_ms,
        input_tokens: 0,
        output_tokens: 0,
        requests: 0,
        cost_usd: None,
        not_modelled: Vec::new(),
        chats: Vec::new(),
    };
    if let Err(error) = crate::shared::client::log_question(server, &record).await {
        tracing::debug!(error = %error.error.message, "the question was not logged");
    }
}

/// The person says the answer to `question` by `plan` is wrong.
pub async fn wrong(
    configuration: &ResolvedConfig,
    question: &str,
    plan: &super::plan::Plan,
    note: Option<String>,
    surface: Surface,
) -> Result<(), AppError> {
    let feedback = Feedback {
        question: question.chars().take(super::MAX_QUESTION).collect(),
        interpretation: plan.interpretation.chars().take(500).collect(),
        shape: plan.shape(),
        plan: serde_json::to_string(plan).map_err(|_| AppError::internal("encode the plan"))?,
        note: note.filter(|note| !note.trim().is_empty()),
        surface,
    };
    feedback.validate()?;
    crate::shared::client::question_feedback(
        crate::core::required_shared(configuration)?,
        &feedback,
    )
    .await
}

/// A shape asked more than once, ranked by repeats × cost × rung.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "RecurringQuestion")]
pub struct Recurring {
    pub shape: String,
    /// Its steps' methods, in order.
    pub methods: Vec<String>,
    pub top_rung: u8,
    pub repeats: u64,
    pub tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    pub last_asked: String,
    /// Gaps it named, for a new measure.
    pub not_modelled: Vec<String>,
    pub rank: f64,
}

#[derive(Deserialize)]
struct Logged {
    shape: String,
    #[serde(default)]
    top_rung: u8,
    #[serde(default)]
    steps: Vec<LoggedStep>,
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cost_usd: Option<f64>,
    #[serde(default)]
    not_modelled: Vec<String>,
}

/// Every shape asked at least twice, most worth acting on first.
pub async fn recurring(configuration: &ResolvedConfig) -> Result<Vec<Recurring>, AppError> {
    Ok(every(configuration)
        .await?
        .into_iter()
        .filter(|shape| shape.repeats >= OFFER_AFTER && !shape.methods.is_empty())
        .collect())
}

/// Every logged shape, ranked.
async fn every(configuration: &ResolvedConfig) -> Result<Vec<Recurring>, AppError> {
    let query = super::lookups::query_of(
        None,
        "SELECT parameters, occurred_at FROM usage WHERE operation = 'question' ORDER BY occurred_at DESC".into(),
        BTreeMap::new(),
        None,
        READ,
    );
    let result = crate::shared::client::analytics::query(
        crate::core::required_shared(configuration)?,
        &query,
    )
    .await?;
    let mut shapes: BTreeMap<String, Recurring> = BTreeMap::new();
    for row in &result.rows {
        let Some(logged) = text(&result, row, "parameters")
            .and_then(|raw| serde_json::from_str::<Logged>(&raw).ok())
        else {
            continue;
        };
        let at = text(&result, row, "occurred_at").unwrap_or_default();
        let entry = shapes
            .entry(logged.shape.clone())
            .or_insert_with(|| Recurring {
                shape: logged.shape.clone(),
                methods: logged
                    .steps
                    .iter()
                    .map(|step| step.method.clone())
                    .collect(),
                top_rung: logged.top_rung,
                repeats: 0,
                tokens: 0,
                cost_usd: None,
                last_asked: at,
                not_modelled: Vec::new(),
                rank: 0.0,
            });
        entry.repeats += 1;
        entry.tokens += logged.input_tokens + logged.output_tokens;
        if let Some(cost) = logged.cost_usd {
            entry.cost_usd = Some(entry.cost_usd.unwrap_or(0.0) + cost);
        }
        for gap in logged.not_modelled {
            if !entry.not_modelled.contains(&gap) && entry.not_modelled.len() < 5 {
                entry.not_modelled.push(gap);
            }
        }
    }
    let mut ranked: Vec<Recurring> = shapes
        .into_values()
        .map(|mut shape| {
            #[expect(clippy::cast_precision_loss, reason = "a ranking")]
            let spend = shape.cost_usd.unwrap_or(shape.tokens as f64 / 1_000_000.0);
            #[expect(clippy::cast_precision_loss, reason = "a ranking")]
            let rank =
                shape.repeats as f64 * (1.0 + spend * 100.0) * (1.0 + f64::from(shape.top_rung));
            shape.rank = rank;
            shape
        })
        .collect();
    ranked.sort_by(|a, b| b.rank.total_cmp(&a.rank));
    Ok(ranked)
}

/// Times `shape` was asked before, as the log holds it.
pub(super) async fn asked_before(configuration: &ResolvedConfig, shape: &str) -> u64 {
    every(configuration)
        .await
        .ok()
        .and_then(|shapes| shapes.into_iter().find(|found| found.shape == shape))
        .map_or(0, |found| found.repeats)
}

/// Whether to offer saving a question of `shape`: asked before, and not
/// already a saved question's method.
pub(super) async fn offer(configuration: &ResolvedConfig, shape: &str) -> bool {
    let before = asked_before(configuration, shape).await;
    // The log counts this question once it is reported, after the offer.
    if before + 1 < OFFER_AFTER {
        return false;
    }
    !super::saved::list(configuration)
        .await
        .unwrap_or_default()
        .iter()
        .any(|saved| saved.shape == shape)
}
