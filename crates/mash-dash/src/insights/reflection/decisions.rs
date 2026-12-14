//! Friction counted by the configured decision service (`[decisions]`):
//! before Mashy writes a month, each candidate prompt the Insights runtime
//! names is sent, with the end of the agent's message before it, to the
//! service, which judges whether the person pushed back on the agent. The
//! scores go back to the runtime, which keeps each with the period and
//! counts those at or above [`THRESHOLD`]. A plain page view never scores:
//! only writing a month does.
//!
//! A prompt is sent once. The runtime names only the candidates with no kept
//! score by this scorer for what the prompt reads now, so writing a month
//! again sends its new and changed prompts and nothing else, and a month
//! whose prompts are unchanged sends nothing. When the service refuses
//! part-way, the scores that arrived are kept before the writing fails, and
//! the next writing asks for the rest; nothing here tries again by itself.
//!
//! Asking the service is `scoring`'s; the runtime keeps the scores for the
//! period on their own, so a later read of the month, saving its writeup
//! included, counts friction from them. Scores that do not come back with
//! the facts stop the writing: Mashy never writes such a month unscored.
use super::scoring::{REQUEST_DEADLINE, Scoring, THRESHOLD, score, scorer};
#[cfg(test)]
#[path = "decisions_tests.rs"]
mod tests;
use crate::{AppError, Dash};
use mash_app::{
    config::Decisions,
    core::insights::{
        self,
        reflection::{self, Pushback, Skipped},
    },
};

/// What the decisions step did, logged once at its end: counts, tokens and
/// how it ended, never text or keys.
#[derive(Default)]
struct Tally {
    step: &'static str,
    prompts: u64,
    candidates: usize,
    reused: u64,
    scores: usize,
    input_tokens: u64,
}

/// The month's facts with friction scored by the decision service: `current`
/// itself when every prompt already has its score by this scorer.
pub(super) async fn judge(
    state: &Dash,
    period: reflection::Period,
    decisions: &Decisions,
    current: reflection::Context,
    scope: Option<insights::documents::Scope>,
) -> Result<reflection::Context, AppError> {
    let started = std::time::Instant::now();
    let mut tally = Tally {
        step: "start",
        ..Tally::default()
    };
    let result = judged(state, period, decisions, current, scope, &mut tally).await;
    let elapsed_ms = mash_model::progress::milliseconds(started);
    match &result {
        Ok(reflection) => tracing::info!(
            step = tally.step,
            prompts = tally.prompts,
            candidates = tally.candidates,
            reused = tally.reused,
            scores = tally.scores,
            input_tokens = tally.input_tokens,
            pushback = reflection
                .friction
                .as_ref()
                .map(|friction| friction.pushback.prompts),
            elapsed_ms,
            outcome = "success",
            "reflection_decisions"
        ),
        Err(error) => tracing::info!(
            step = tally.step,
            prompts = tally.prompts,
            candidates = tally.candidates,
            reused = tally.reused,
            scores = tally.scores,
            input_tokens = tally.input_tokens,
            elapsed_ms,
            outcome = "error",
            error_kind = ?error.error.kind,
            "reflection_decisions"
        ),
    }
    result
}

async fn judged(
    state: &Dash,
    period: reflection::Period,
    decisions: &Decisions,
    current: reflection::Context,
    scope: Option<insights::documents::Scope>,
    tally: &mut Tally,
) -> Result<reflection::Context, AppError> {
    let scorer = scorer(decisions);
    let limit = decisions.max_prompts_per_month;
    tally.step = "prompts";
    let found = super::execute(
        state,
        insights::Request::ReflectionPrompts(Box::new(reflection::Prompts {
            nodes: None,
            expected_source_revision: scope.as_ref().map(|_| current.source_revision.clone()),
            scope: scope.clone(),
            period: period.clone(),
            limit,
            scorer: Some(scorer.clone()),
        })),
    )
    .await?;
    let insights::Response::ReflectionPrompts(found) = found else {
        return Err(super::unexpected());
    };
    tally.prompts = found.prompts;
    tally.candidates = found.candidates.len();
    tally.reused = found.reused;
    let over = found.prompts > u64::from(limit);
    // Nothing to judge and no kept score to drop: the facts stand as read.
    if !over
        && found.candidates.is_empty()
        && found.dropped == 0
        && carries(&current, &scorer, false)
    {
        tally.step = "already_scored";
        return Ok(current);
    }
    tally.step = "score";
    let Scoring { pushback, stopped } = score_candidates(decisions, *found, scorer, over).await?;
    tally.scores = pushback.scores.len();
    tally.input_tokens = pushback.input_tokens;
    if let Some(refusal) = stopped
        && pushback.scores.is_empty()
    {
        return Err(refusal.into());
    }
    tally.step = "keep";
    let skipped = pushback.skipped.is_some();
    let scorer = pushback.scorer.clone();
    let answer = super::execute(
        state,
        insights::Request::ReflectionScored(Box::new(reflection::Scored {
            nodes: None,
            scope,
            period,
            pushback,
        })),
    )
    .await;
    if let Some(refusal) = stopped {
        // What arrived was paid for and is kept; the month is not written,
        // and the next writing asks only for the prompts still unscored.
        tally.step = if answer.is_ok() {
            "stopped_kept"
        } else {
            "stopped_not_kept"
        };
        return Err(refusal.into());
    }
    let answer = answer?;
    let insights::Response::Reflection(reflection) = answer else {
        return Err(super::unexpected());
    };
    // Mashy writes from these facts: never let it write a month whose paid
    // scores did not come back with them.
    if !carries(&reflection.context, &scorer, skipped) {
        tally.step = "not_kept";
        return Err(AppError::internal(
            "Mash Insights did not keep the decision service's friction scores with the month, so Mashy did not write it and nothing was saved. Try again.",
        ));
    }
    tally.step = "kept";
    Ok(*reflection.context)
}

async fn score_candidates(
    decisions: &Decisions,
    found: reflection::Candidates,
    scorer: String,
    over: bool,
) -> Result<Scoring, AppError> {
    if over || found.candidates.is_empty() {
        return Ok(Scoring {
            pushback: Pushback {
                service: decisions.service,
                model: decisions.model.clone(),
                scorer,
                threshold: THRESHOLD,
                input_tokens: 0,
                scores: Vec::new(),
                skipped: over.then_some(Skipped::TooManyPrompts),
            },
            stopped: None,
        });
    }
    let token = decisions.token().ok_or_else(|| {
        AppError::configuration(format!(
            "Set the decision service's key in {} or remove [decisions] to write without friction counts.",
            decisions.token_env
        ))
    })?;
    Ok(score(
        &endpoint(decisions),
        &token,
        decisions,
        found.candidates,
        REQUEST_DEADLINE,
    )
    .await)
}

/// Whether the facts count friction by `scorer`, or say the month had too
/// many prompts when it was skipped.
pub(super) fn carries(context: &reflection::Context, scorer: &str, skipped: bool) -> bool {
    if skipped {
        return context.friction_unmeasured == Some(reflection::FrictionUnmeasured::TooManyPrompts);
    }
    context
        .friction
        .as_ref()
        .is_some_and(|friction| friction.scorer == scorer)
}

#[cfg(test)]
tokio::task_local! {
    /// A made-up decision service the tests ask instead.
    pub(super) static TEST_ENDPOINT: String;
}

fn endpoint(decisions: &Decisions) -> String {
    #[cfg(test)]
    if let Ok(made_up) = TEST_ENDPOINT.try_with(Clone::clone) {
        return made_up;
    }
    decisions.endpoint().to_owned()
}
