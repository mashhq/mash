//! Answering a free-form question about the person's history by the
//! cheapest method that can, and saying how. A question becomes a plan
//! (see [`plan`]): how it was read, whether it can be answered as asked,
//! and typed steps on the ladder, checked in code. The steps run without
//! the model between them; model work is priced from what the cheap steps
//! found and reserved against a ceiling; reading chats waits for the
//! person to approve a budget; one reduce writes the answer from claims
//! and counts. Every answer carries the same header on every surface.
//! Report sections, Mashy and agents all ask through here.
//!
//! Who reads decides the top of the ladder: with a model
//! ([`Reader::Model`], the configured `[assistant]` service; its `model`
//! plans and runs relevance tests, its `reflection_model` reads and
//! writes), Mash writes the answer and checks it; with the calling agent
//! ([`Reader::Caller`]), the agent gets the evidence and writes it.
pub mod actions;
pub mod answer;
mod ask;
mod checks;
mod citing;
mod compose;
mod early;
mod estimate;
pub mod examples;
mod execution;
mod extract;
mod glossary;
pub mod header;
mod lookups;
mod measure;
mod measured;
mod methods;
#[cfg(test)]
mod model_tests;
pub(crate) mod patterns;
pub mod plan;
mod planner;
pub mod progress;
mod purse;
mod reading;
mod run;
pub mod saved;
mod search;
pub mod shapes;
mod statements;
mod statements_search;
mod steps;
mod tallies;
#[cfg(test)]
mod tests;
mod values;

use crate::AppError;
use crate::analytics::QueryScope;
use crate::config::ResolvedConfig;
use crate::shared::protocol::questions::Surface;
pub use answer::Answer;
pub use ask::{answer, answer_with_progress};
pub use plan::Plan;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Characters of a question.
pub const MAX_QUESTION: usize = 500;

/// A question, its scope, and the plan to answer it by.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "QuestionRequest")]
pub struct Request {
    /// The question, as the person asked it.
    pub question: String,
    /// Machines to read; all the caller may read when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    /// The period, projects, agents or chats the question is about.
    #[serde(default)]
    pub scope: QueryScope,
    /// IANA time zone for days and for grouping by day, week or month;
    /// UTC when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// The plan. An agent writes one; without it a saved question that
    /// matches is run, else the configured model writes one. To re-ask by
    /// another reading, send the answer's plan's alternative as the plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    /// The token of the budget the person approved for reading chats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<String>,
}

/// Who reads what the steps found and writes the answer.
pub enum Reader {
    /// The calling agent: it gets the evidence.
    Caller,
    /// The configured model, through Mash's model client.
    Model(Model),
}

/// The configured service with its key: `model` plans and tests
/// relevance; `strong` reads chats and writes the answer.
pub struct Model {
    pub base_url: String,
    pub token: String,
    pub model: String,
    pub strong: String,
    /// The service's general setting; bounded question calls disable it.
    pub reasoning: crate::config::Reasoning,
}

impl Model {
    fn endpoint(&self, reasons: Option<bool>) -> crate::model::Endpoint<'_> {
        crate::model::Endpoint {
            base_url: &self.base_url,
            token: &self.token,
            model: &self.model,
            reasoning: if reasons == Some(false) {
                crate::config::Reasoning::default()
            } else {
                crate::config::Reasoning {
                    effort: Some(crate::config::ReasoningEffort::None),
                    max_tokens: None,
                }
            },
        }
    }

    /// The strong model as extracting claims, reading chats and writing the
    /// answer ask it: with reasoning off, as annotation runs, whatever
    /// `reasoning_effort` says for Mashy. Planning and relevance use the same
    /// policy. Their replies are
    /// held to a reply's room, which reasoning would spend (an extract at
    /// effort `low` reasoned through its whole allowance). On the planted
    /// questions reasoning off answered as well as `low` with reasoning
    /// headroom, and that headroom pushed approved reads past their
    /// budgets. A model the service lists as taking no reasoning parameter
    /// is sent none.
    fn reading_endpoint(&self, reasons: Option<bool>) -> crate::model::Endpoint<'_> {
        crate::model::Endpoint {
            model: &self.strong,
            ..self.endpoint(reasons)
        }
    }
}

/// Where the question was asked, and a report section's kept plan.
pub struct Asked {
    pub surface: Surface,
    /// When the report section kept the plan it sends, RFC 3339: its
    /// answer then says the saved method ran.
    pub kept_at: Option<String>,
}

impl Request {
    fn validate(&self) -> Result<(), AppError> {
        let length = self.question.trim().chars().count();
        if length == 0 || length > MAX_QUESTION {
            return Err(AppError::usage(format!(
                "a question has 1 to {MAX_QUESTION} characters"
            )));
        }
        self.scope.validate()?;
        if let Some(zone) = &self.time_zone
            && jiff::tz::db().get(zone).is_err()
        {
            return Err(AppError::usage(format!(
                "{zone:?} is not an IANA time zone"
            )));
        }
        if let Some(plan) = &self.plan {
            plan.validate()?;
        }
        Ok(())
    }
}

/// One lookup from rungs 0 and 1 on its own, checked like a plan's step:
/// what Mashy asks for when it reads stored notes, time or memory. Nothing
/// is logged.
pub async fn look_up(
    configuration: &ResolvedConfig,
    scope: QueryScope,
    time_zone: Option<String>,
    method: plan::Method,
) -> Result<(answer::StepResult, Vec<crate::analytics::FieldCoverage>), AppError> {
    if method.rung() > 1 || matches!(method, plan::Method::Sql { .. }) {
        return Err(AppError::usage(
            "only saved memory and lookups over stored notes and measures run on their own",
        ));
    }
    let plan = Plan::answering(
        "lookup",
        vec![plan::Step {
            id: "lookup".into(),
            need: "lookup".into(),
            proxy: None,
            method,
        }],
    );
    scope.validate()?;
    let time_zone = time_zone.unwrap_or_else(|| "UTC".into());
    let plan = planner::checked(plan, None, &scope, &time_zone)
        .map_err(|problem| AppError::usage(format!("lookup: {problem}")))?;
    let mut run = run::Run::new(configuration, None, scope, time_zone);
    let ask = steps::Ask {
        question: "",
        plan: &plan,
        approved: None,
        pricing: None,
        planning: estimate::Tokens::default(),
    };
    let mut ran = steps::run(&mut run, &ask).await;
    let step = ran
        .steps
        .pop()
        .ok_or_else(|| AppError::internal("a lookup ran no step"))?;
    if step.state == answer::StepState::Failed {
        return Err(AppError::usage(step.reason.unwrap_or_default()));
    }
    Ok((step, ran.coverage))
}

/// How many of the scope's chats have annotations, chapter notes and
/// topics, by state (current, stale, missing, failed, excluded).
pub async fn coverage(
    configuration: &ResolvedConfig,
    scope: QueryScope,
) -> Result<std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>, AppError> {
    scope.validate()?;
    let run = run::Run::new(configuration, None, scope, "UTC".into());
    planner::coverage(&run).await
}

/// The source the analytical views name a machine's chats by.
pub async fn source_of(
    configuration: &ResolvedConfig,
    node: &str,
) -> Result<Option<String>, AppError> {
    let run = run::Run::new(configuration, None, QueryScope::default(), "UTC".into());
    let result = run
        .query(
            statements::SOURCES.into(),
            std::collections::BTreeMap::new(),
            None,
            1024,
        )
        .await?;
    Ok(result.rows.iter().find_map(|row| {
        (lookups::text(&result, row, "node").as_deref() == Some(node))
            .then(|| lookups::text(&result, row, "id"))
            .flatten()
    }))
}

/// Check `plan` as a question's plan is checked, its measures compiled
/// against the builder catalogue.
pub fn check(plan: Plan, scope: &QueryScope, time_zone: &str) -> Result<Plan, String> {
    planner::checked(plan, None, scope, time_zone)
}
