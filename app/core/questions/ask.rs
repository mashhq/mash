//! One question, start to end: find its plan (the caller's, a saved
//! question's, or the planner's), settle its outcome (answer, ask which
//! reading, or say it cannot be answered), resolve its slots against the
//! history's own names, run its steps, have the reduce write the answer,
//! and report it to the question log.
use super::answer::{Answer, HeaderState, SavedMatch, Spend};
use super::header::{self, Reading};
use super::plan::{Outcome, Plan};
use super::steps::{self, Ask};
use super::values::{self, Resolved};
use super::{Asked, Reader, Request, planner, run, saved, shapes};
use crate::AppError;
use crate::config::ResolvedConfig;
use crate::shared::protocol::questions::Planner;
use std::time::Instant;

/// Answer `request`: plan, run the steps, and read what they found.
pub async fn answer(
    configuration: &ResolvedConfig,
    request: Request,
    reader: &Reader,
    asked: Asked,
) -> Result<Answer, AppError> {
    answer_with_progress(
        configuration,
        request,
        reader,
        asked,
        super::progress::current(),
    )
    .await
}

/// Answer with bounded, replacement progress snapshots. The returned answer
/// remains authoritative; a failed request clears any provisional parts.
pub async fn answer_with_progress(
    configuration: &ResolvedConfig,
    request: Request,
    reader: &Reader,
    asked: Asked,
    progress: super::progress::Progress,
) -> Result<Answer, AppError> {
    let result = answering(configuration, request, reader, asked, &progress).await;
    progress.finish(result.is_ok());
    result
}

async fn answering(
    configuration: &ResolvedConfig,
    request: Request,
    reader: &Reader,
    asked: Asked,
    progress: &super::progress::Progress,
) -> Result<Answer, AppError> {
    request.validate()?;
    let started = Instant::now();
    let time_zone = request.time_zone.clone().unwrap_or_else(|| "UTC".into());
    let mut run = run::Run::new(
        configuration,
        request.nodes.clone(),
        request.scope.clone(),
        time_zone.clone(),
    );
    run.progress = progress.clone();
    if let Reader::Model(model) = reader {
        run.model = Some(model);
    }
    let (names, planning_model) = tokio::join!(values::read(&run), async {
        match reader {
            Reader::Model(model) => {
                crate::model::pricing::model_listed(&model.base_url, &model.token, &model.model)
                    .await
            }
            Reader::Caller => crate::model::pricing::Model::default(),
        }
    });
    let names = names.unwrap_or_default();
    run.planning_reasons = planning_model.reasoning;
    let mut spend = Spend::default();
    let (mut plan, planned_by, mut matched) =
        match planned(&mut run, &request, reader, &asked, &names, &mut spend).await {
            Ok(found) => found,
            Err(error) => {
                shapes::failed(
                    configuration,
                    asked.surface,
                    Planner::Model,
                    elapsed(started),
                )
                .await;
                return Err(error);
            }
        };
    use_saved(configuration, &mut plan, &mut matched).await?;
    progress.plan(&plan);
    let listed = match reader {
        Reader::Model(model) if model.model == model.strong => planning_model,
        Reader::Model(model) => {
            crate::model::pricing::model_listed(&model.base_url, &model.token, &model.strong).await
        }
        Reader::Caller => crate::model::pricing::Model::default(),
    };
    let pricing = listed.pricing;
    run.reasons = listed.reasoning;
    // Planning was charged whatever comes of the plan.
    spend.cost_usd = run.planning.cost(pricing).0;
    let ask_first = asks_first(&plan);
    let mut answer = blank(
        &request.question,
        &plan,
        &request.scope,
        &spend,
        matched.clone(),
    );
    if ask_first {
        answer.header.state = match plan.outcome {
            Outcome::Unanswerable => HeaderState::Unanswerable,
            _ => HeaderState::Clarify,
        };
        planning_only(&mut answer);
        return Ok(finish(configuration, answer, &asked, planned_by, started).await);
    }
    match values::resolve(
        &plan.slots,
        &names,
        &request.scope,
        request.nodes.as_ref(),
        &time_zone,
    ) {
        Resolved::Scope(scope, nodes) => {
            run.scope = *scope;
            run.nodes = nodes;
        }
        Resolved::Unknown(unknown) => {
            answer.plan.nearest = unknown.clone();
            answer.header.state = HeaderState::Clarify;
            answer.header.not_modelled = unknown;
            planning_only(&mut answer);
            return Ok(finish(configuration, answer, &asked, planned_by, started).await);
        }
    }
    let carried = Carried {
        reader,
        pricing,
        spend,
        matched,
        planned_by,
        started,
    };
    carried_out(&mut run, &request, &plan, &asked, carried, answer).await
}

/// What the run needs from planning.
struct Carried<'r> {
    reader: &'r Reader,
    pricing: Option<crate::model::pricing::Pricing>,
    spend: Spend,
    matched: Option<SavedMatch>,
    planned_by: Planner,
    started: Instant,
}

/// Run the plan's steps, have the reduce write the answer, and report it.
async fn carried_out(
    run: &mut run::Run<'_>,
    request: &Request,
    plan: &Plan,
    asked: &Asked,
    carried: Carried<'_>,
    mut answer: Answer,
) -> Result<Answer, AppError> {
    let Carried {
        reader,
        pricing,
        mut spend,
        matched,
        planned_by,
        started,
    } = carried;
    let configuration = run.configuration;
    if let Reader::Model(model) = reader {
        run.calibration = super::estimate::calibration(run, &model.strong).await;
    }
    let ask = Ask {
        question: &request.question,
        plan,
        approved: request.approved.as_deref(),
        pricing,
        planning: super::estimate::Tokens {
            input: spend.input_tokens,
            output: spend.output_tokens,
        },
    };
    let mut ran = steps::run(run, &ask).await;
    let reading = match reader {
        Reader::Caller => Reading::Caller,
        Reader::Model(_) if ran.pending.is_some() => Reading::Pending,
        Reader::Model(_) => Reading::Written,
    };
    if let Some(parts) = ran.early_parts.take() {
        answer.parts = parts;
    } else if reading == Reading::Written {
        match super::compose::write(run, &request.question, &mut ran).await {
            Ok(parts) => answer.parts = parts,
            Err(error) => {
                shapes::failed(configuration, asked.surface, planned_by, elapsed(started)).await;
                return Err(error);
            }
        }
    }
    let purse = run.purse.spent();
    spend.input_tokens += purse.input_tokens;
    spend.output_tokens += purse.output_tokens;
    spend.requests += u32::try_from(purse.requests).unwrap_or(u32::MAX);
    spend.over_estimate = run.purse.over_estimate();
    // What the service charged where it says so, else listed prices.
    let mut spent = run.planning;
    spent.add(purse);
    spend.cost_usd = spent.cost(pricing).0;
    answer.header = header::header(plan, &ran.steps, reading, &ran.coverage, &spend, matched);
    answer.header.estimate = ran
        .estimate
        .as_ref()
        .map(|estimate| super::estimate::line(estimate, spend.over_estimate));
    answer.estimate = ran.estimate.take();
    answer.scope = run.scope.clone();
    answer.steps = ran.steps;
    answer.coverage = ran.coverage;
    answer.unrecorded = ran.unrecorded;
    answer.pending = ran.pending;
    answer.annotate = ran.annotate;
    answer.spend = spend;
    answer.source_revision = ran.revision;
    if answer.header.state == HeaderState::Answered && answer.header.saved.is_none() {
        answer.offer_save = shapes::offer(configuration, &plan.shape()).await;
    }
    Ok(finish(configuration, answer, asked, planned_by, started).await)
}

/// Ask first only when the readings differ in rung; else answer the
/// stated one and offer the others as re-asks.
fn asks_first(plan: &Plan) -> bool {
    match plan.outcome {
        Outcome::Unanswerable => true,
        Outcome::Clarify => {
            plan.steps.is_empty()
                || plan.alternatives.iter().any(|alternative| {
                    Plan::top_rung(&alternative.steps) != Plan::top_rung(&plan.steps)
                })
        }
        Outcome::Answer => false,
    }
}

/// An answer that stops after planning: what planning spent is its
/// estimate, shown in the header; nothing when no model planned.
fn planning_only(answer: &mut Answer) {
    let spend = &answer.spend;
    if spend.requests == 0 {
        return;
    }
    let estimate =
        super::estimate::planning_only(spend.input_tokens + spend.output_tokens, spend.cost_usd);
    answer.header.estimate = Some(super::estimate::line(&estimate, false));
    answer.estimate = Some(estimate);
}

/// An answer before anything has run.
fn blank(
    question: &str,
    plan: &Plan,
    scope: &crate::analytics::QueryScope,
    spend: &Spend,
    matched: Option<SavedMatch>,
) -> Answer {
    Answer {
        question: question.to_owned(),
        header: header::header(plan, &[], Reading::Caller, &[], spend, matched),
        plan: plan.clone(),
        scope: scope.clone(),
        parts: Vec::new(),
        steps: Vec::new(),
        coverage: Vec::new(),
        unrecorded: Vec::new(),
        pending: None,
        annotate: None,
        offer_save: false,
        estimate: None,
        spend: spend.clone(),
        elapsed_ms: 0,
        source_revision: None,
    }
}

/// A saved question's method in place of the plan's empty steps.
async fn use_saved(
    configuration: &ResolvedConfig,
    plan: &mut Plan,
    matched: &mut Option<SavedMatch>,
) -> Result<(), AppError> {
    let Some(id) = plan.saved.clone() else {
        return Ok(());
    };
    let method = saved::by_id(configuration, &id).await?;
    matched.get_or_insert_with(|| SavedMatch {
        id: method.id.clone(),
        phrasing: method.phrasings.first().cloned().unwrap_or_default(),
        saved_at: method.saved_at.clone(),
    });
    plan.steps = method.steps;
    plan.saved = None;
    if plan.interpretation.is_empty() {
        plan.interpretation = method.interpretation;
    }
    Ok(())
}

async fn finish(
    configuration: &ResolvedConfig,
    mut answer: Answer,
    asked: &Asked,
    planned_by: Planner,
    started: Instant,
) -> Answer {
    answer.elapsed_ms = elapsed(started);
    shapes::log(configuration, &answer, asked.surface, planned_by).await;
    answer
}

fn elapsed(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The plan: the caller's, a saved question's whose phrasing the question
/// is, or one the model writes; and who wrote it, and the saved question
/// it is, if any.
async fn planned(
    run: &mut run::Run<'_>,
    request: &Request,
    reader: &Reader,
    asked: &Asked,
    names: &values::Values,
    spend: &mut Spend,
) -> Result<(Plan, Planner, Option<SavedMatch>), AppError> {
    if let Some(plan) = request.plan.clone() {
        let plan = planner::checked(plan, run.nodes.as_deref(), &run.scope, &run.time_zone)
            .map_err(|problem| AppError::usage(format!("question plan: {problem}")))?;
        return Ok(match (&asked.kept_at, reader) {
            (Some(kept_at), _) => {
                let matched = SavedMatch {
                    id: plan.shape()[..32].to_owned(),
                    phrasing: request.question.clone(),
                    saved_at: kept_at.clone(),
                };
                (plan, Planner::Kept, Some(matched))
            }
            (None, Reader::Caller) => (plan, Planner::Caller, None),
            (None, Reader::Model(_)) => (plan, Planner::Kept, None),
        });
    }
    if let Some((method, phrasing)) = saved::matching(run.configuration, &request.question).await {
        let mut plan = Plan::answering(&method.interpretation, Vec::new());
        plan.saved = Some(method.id.clone());
        let matched = SavedMatch {
            id: method.id,
            phrasing,
            saved_at: method.saved_at,
        };
        return Ok((plan, Planner::Saved, Some(matched)));
    }
    let Reader::Model(model) = reader else {
        return Err(AppError::usage(
            "write a plan for the question: call without a plan for the ladder and examples",
        ));
    };
    let written = planner::plan(
        run,
        &model.endpoint(run.planning_reasons),
        &request.question,
        names,
    )
    .await?;
    spend.input_tokens += written.input_tokens;
    spend.output_tokens += written.output_tokens;
    spend.requests += written.requests;
    spend.plan_corrected = written.requests > 1;
    run.planning = written.spent;
    let plan = written.plan.map_err(|problem| {
        AppError::configuration(format!(
            "The model's plan did not pass Mash's checks: {problem}"
        ))
    })?;
    // A saved question the model chose is named by its first phrasing once
    // its method is read.
    let by = if plan.saved.is_some() {
        Planner::Saved
    } else {
        Planner::Model
    };
    Ok((plan, by, None))
}
