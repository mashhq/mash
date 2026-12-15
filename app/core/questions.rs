//! Answering a free-form question about the person's history by the
//! cheapest method that can: a plan of typed steps on the ladder (see
//! [`plan`]), checked in code, run step by step, and an answer that says
//! how it was made, what it covers, which messages it rests on, and what
//! it cost. Report sections, Mashy and agents all ask through here.
//!
//! Who reads what the steps found decides the top of the ladder: with a
//! model ([`Reader::Model`], the configured `[assistant]` service), Mash
//! writes the answer and checks it; with the calling agent
//! ([`Reader::Caller`]), the agent gets the evidence and writes the answer
//! itself. Reading chats themselves waits, either way, for the person to
//! approve an estimate.
pub mod answer;
mod checks;
mod compose;
pub mod examples;
mod how;
mod lookups;
mod measure;
mod measured;
pub(crate) mod patterns;
pub mod plan;
mod planner;
mod reading;
mod run;
pub mod saved;
mod statements;
#[cfg(test)]
mod tests;

use crate::AppError;
use crate::analytics::QueryScope;
use crate::config::{ReasoningEffort, ResolvedConfig};
use crate::shared::protocol::questions::{Planner, Surface};
pub use answer::Answer;
pub use plan::Plan;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::time::Instant;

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
    /// IANA time zone for grouping by day, week or month; UTC when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// The plan. An agent writes one; without it the configured model
    /// writes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Plan>,
    /// The token of the estimate the person approved for reading chats.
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

/// The configured service and model, with its key.
pub struct Model {
    pub base_url: String,
    pub token: String,
    pub model: String,
    pub reasoning_effort: Option<ReasoningEffort>,
}

impl Model {
    fn endpoint(&self) -> crate::model::Endpoint<'_> {
        crate::model::Endpoint {
            base_url: &self.base_url,
            token: &self.token,
            model: &self.model,
            reasoning_effort: self.reasoning_effort,
        }
    }
}

/// Where the answer is kept: a report section's key, or nowhere.
pub struct Asked {
    pub surface: Surface,
    pub keep: Option<String>,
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
            && (zone.is_empty()
                || zone.len() > 64
                || !zone
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+')))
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

/// Answer `request`: reuse a kept answer when history is unchanged, else
/// plan, run the steps, and read what they found.
pub async fn answer(
    configuration: &ResolvedConfig,
    request: Request,
    reader: &Reader,
    asked: Asked,
) -> Result<Answer, AppError> {
    request.validate()?;
    let started = Instant::now();
    let mut run = run::Run::new(
        configuration,
        request.nodes.clone(),
        request.scope.clone(),
        request.time_zone.clone().unwrap_or_else(|| "UTC".into()),
    );
    if let Some(found) = reused(configuration, &request, &asked).await {
        how::log(configuration, &found, asked.surface, Planner::Reused, 0).await;
        return Ok(found);
    }
    let mut spend = answer::Spend::default();
    let (plan, planned_by) =
        the_plan(&mut run, &request, reader, &asked, &started, &mut spend).await?;
    let pricing = match reader {
        Reader::Model(model) => {
            crate::model::pricing::cached(&model.base_url, &model.token, &model.model).await
        }
        Reader::Caller => None,
    };
    let approval = run::Approval {
        question: &request.question,
        approved: request.approved.as_deref(),
        pricing,
    };
    let mut ran = run::steps(&mut run, &plan, &approval).await;
    let mut parts = Vec::new();
    if ran.pending.is_none() {
        match reader {
            Reader::Model(model) => {
                match compose::write(model, &request.question, &plan, &mut ran, &mut spend).await {
                    Ok(written) => parts = written,
                    Err(error) => {
                        how::failed(
                            configuration,
                            &request.question,
                            asked.surface,
                            planned_by,
                            &started,
                        )
                        .await;
                        return Err(error);
                    }
                }
            }
            Reader::Caller => {
                for step in &mut ran.steps {
                    if matches!(step.method.as_str(), "read" | "read_chats") {
                        step.state = answer::StepState::Yours;
                    }
                }
            }
        }
    }
    spend.cost_usd = pricing.map(|price| price.cost(spend.input_tokens, spend.output_tokens));
    let found = Answer {
        question: request.question.clone(),
        how: how::lines(
            &plan,
            &ran.steps,
            match reader {
                Reader::Caller => how::Reading::Caller,
                Reader::Model(_) if ran.pending.is_some() => how::Reading::Pending,
                Reader::Model(_) => how::Reading::Written,
            },
        ),
        plan,
        scope: request.scope.clone(),
        parts,
        steps: ran.steps,
        coverage: ran.coverage,
        unrecorded: ran.unrecorded,
        pending: ran.pending,
        spend,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        source_revision: ran.revision,
        reused: false,
    };
    how::log(
        configuration,
        &found,
        asked.surface,
        planned_by,
        found.elapsed_ms,
    )
    .await;
    if let Some(key) = asked.keep
        && found.pending.is_none()
    {
        saved::keep(configuration, key, request.nodes.as_ref(), &found).await?;
    }
    Ok(found)
}

/// The caller's plan, checked, or one the model writes.
async fn the_plan(
    run: &mut run::Run<'_>,
    request: &Request,
    reader: &Reader,
    asked: &Asked,
    started: &Instant,
    spend: &mut answer::Spend,
) -> Result<(Plan, Planner), AppError> {
    Ok(match (request.plan.clone(), reader) {
        (Some(plan), _) => {
            let plan = planner::checked(plan, run.nodes.as_deref(), &run.scope, &run.time_zone)
                .map_err(|problem| AppError::usage(format!("question plan: {problem}")))?;
            let by = if matches!(reader, Reader::Caller) {
                Planner::Caller
            } else {
                Planner::Kept
            };
            (plan, by)
        }
        (None, Reader::Model(model)) => {
            let planned = planner::plan(run, &model.endpoint(), &request.question).await?;
            spend.input_tokens += planned.input_tokens;
            spend.output_tokens += planned.output_tokens;
            spend.requests += planned.requests;
            let plan = match planned.plan {
                Ok(plan) => plan,
                Err(problem) => {
                    how::failed(
                        run.configuration,
                        &request.question,
                        asked.surface,
                        Planner::Model,
                        started,
                    )
                    .await;
                    return Err(AppError::configuration(format!(
                        "The model's plan did not pass Mash's checks: {problem}"
                    )));
                }
            };
            (plan, Planner::Model)
        }
        (None, Reader::Caller) => {
            return Err(AppError::usage(
                "write a plan for the question: see this tool's description and examples",
            ));
        }
    })
}

/// A kept answer to the same question over the same scope while history
/// is unchanged: a report section's own, or one kept by another report.
async fn reused(
    configuration: &ResolvedConfig,
    request: &Request,
    asked: &Asked,
) -> Option<Answer> {
    let revision = crate::core::insights::revision(configuration, request.nodes.clone())
        .await
        .ok()?;
    let found = match &asked.keep {
        Some(key) => saved::get(configuration, key)
            .await
            .ok()
            .flatten()
            .filter(|kept| {
                kept.source_revision.as_deref() == Some(revision.as_str())
                    && Some(&kept.plan) == request.plan.as_ref()
                    && kept.question == request.question
                    && kept.scope == request.scope
            }),
        None => saved::find(
            configuration,
            &request.question,
            request.nodes.as_ref(),
            &request.scope,
            &revision,
        )
        .await
        .ok()
        .flatten(),
    }?;
    Some(Answer {
        reused: true,
        ..found
    })
}

/// One lookup from rungs 0 and 1 on its own, checked like a plan's step:
/// what Mashy asks for when it reads stored notes, time or memory. Nothing
/// is logged; the dashboard's question is.
pub async fn look_up(
    configuration: &ResolvedConfig,
    scope: QueryScope,
    time_zone: Option<String>,
    method: plan::Method,
) -> Result<(answer::StepResult, Vec<crate::analytics::FieldCoverage>), AppError> {
    if method.rung() > 1 {
        return Err(AppError::usage(
            "only saved memory and lookups over stored notes and measures run on their own",
        ));
    }
    let plan = Plan {
        steps: vec![plan::Step {
            id: "lookup".into(),
            need: "lookup".into(),
            proxy: None,
            method,
        }],
    };
    scope.validate()?;
    let time_zone = time_zone.unwrap_or_else(|| "UTC".into());
    let plan = planner::checked(plan, None, &scope, &time_zone)
        .map_err(|problem| AppError::usage(format!("lookup: {problem}")))?;
    let mut run = run::Run::new(configuration, None, scope, time_zone);
    let approval = run::Approval {
        question: "",
        approved: None,
        pricing: None,
    };
    let mut ran = run::steps(&mut run, &plan, &approval).await;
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

/// A report section's kept answer, and whether it is current: the same
/// question and plan over history unchanged since.
pub async fn kept(
    configuration: &ResolvedConfig,
    key: &str,
    question: &str,
    plan: Option<&Plan>,
    nodes: Option<Vec<String>>,
) -> Result<Option<(Answer, bool)>, AppError> {
    let Some(answer) = saved::get(configuration, key).await? else {
        return Ok(None);
    };
    let revision = crate::core::insights::revision(configuration, nodes).await?;
    let current = answer.source_revision.as_deref() == Some(revision.as_str())
        && answer.question == question
        && plan.is_none_or(|plan| *plan == answer.plan);
    Ok(Some((answer, current)))
}
