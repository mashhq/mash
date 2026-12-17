//! Try writing from complete cheap evidence before admitting extraction or
//! chat reading. Sufficiency is a model judgment; citations and coverage of
//! every planned need are checked, and an incomplete draft is never published.
use super::{
    answer::{Part, StepState},
    citing, compose, estimate,
    plan::Step,
    purse::{self, Phase},
    run::Run,
    steps::{Ask, Ran},
};
use crate::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const INSTRUCTIONS: &str = "First decide whether the supplied stored evidence fully answers the question and every required need. \
Do not treat a matching word, a chat summary, missing coverage or a proxy as proof of an exact detail. \
If the question explicitly requests original dialogue or a particular evidence operation, stored notes do not satisfy that requirement. \
Respect the scope and coverage. List in satisfied only the required step IDs whose needs the supplied evidence actually answers. \
If anything is missing, leave its ID out and say what is missing in answer.unrecorded; do not infer missing evidence. \
If all needs are met, write the complete answer now, with an empty answer.unrecorded. ";

#[derive(Serialize)]
struct Input<'a> {
    evidence: compose::Evidence<'a>,
    required: &'a [Step],
    scope: &'a crate::analytics::QueryScope,
    coverage: &'a [crate::analytics::FieldCoverage],
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Draft {
    answer: citing::Draft,
    #[schemars(length(max = 10))]
    satisfied: Vec<String>,
}

pub(super) fn eligible(run: &Run<'_>, ask: &Ask<'_>, ran: &Ran) -> bool {
    run.model.is_some()
        && ask.approved.is_none()
        && ask.plan.not_modelled.is_empty()
        && ask
            .plan
            .steps
            .iter()
            .any(|step| matches!(step.method.rung(), 3 | 4))
        && ran.unrecorded.is_empty()
        && compose::citable(&ran.steps)
        && ran.steps.iter().all(|step| {
            step.state == StepState::Done
                && !step.truncated
                && step.items.len() <= compose::SAMPLE_ITEMS
        })
}

fn checked(draft: Draft, ask: &Ask<'_>, ran: &Ran) -> Result<Option<Vec<Part>>, String> {
    let expected: BTreeSet<_> = ask.plan.steps.iter().map(|step| step.id.as_str()).collect();
    let satisfied: BTreeSet<_> = draft.satisfied.iter().map(String::as_str).collect();
    if satisfied.len() != draft.satisfied.len() || !satisfied.is_subset(&expected) {
        return Err(
            "satisfied: list each covered required step ID at most once; invent none".into(),
        );
    }
    let (parts, missing) = citing::check(draft.answer, ask.question, &ran.steps)?;
    Ok((satisfied == expected && missing.is_empty() && !parts.is_empty()).then_some(parts))
}

/// A complete draft or a failed request ends model work; an incomplete draft
/// leaves the ordinary plan running with the same spent-token meter.
pub(super) async fn finish(
    run: &mut Run<'_>,
    ask: &Ask<'_>,
    ran: &mut Ran,
    costly: &[&Step],
) -> bool {
    let (state, reason) = match answer(run, ask, ran).await {
        Ok(Some(parts)) => {
            run.progress.parts(parts.clone());
            ran.early_parts = Some(parts);
            (
                StepState::Skipped,
                "The stored evidence answered every planned need; no further model step was run.",
            )
        }
        Ok(None) => return false,
        Err(error) => {
            ran.unrecorded.push(error.error.message);
            (
                StepState::Failed,
                "The early answer request failed; nothing was retried.",
            )
        }
    };
    for step in costly {
        let mut result = super::steps::begun(step);
        result.state = state;
        result.reason = Some(reason.into());
        run.progress.completed(&result);
        ran.steps.push(result);
    }
    true
}

pub(super) async fn answer(
    run: &mut Run<'_>,
    ask: &Ask<'_>,
    ran: &Ran,
) -> Result<Option<Vec<Part>>, AppError> {
    let Some(model) = run.model else {
        return Ok(None);
    };
    let input = serde_json::to_string(&Input {
        evidence: compose::evidence(ask.question, &ran.steps, &ran.unrecorded),
        required: &ask.plan.steps,
        scope: &run.scope,
        coverage: &ran.coverage,
    })
    .map_err(|_| AppError::internal("encode the early answer evidence"))?;
    let characters = input.len() + compose::OVERHEAD;
    let likely = characters as u64 / purse::CHARACTERS_PER_TOKEN
        + run
            .calibration
            .reply(estimate::REDUCE_REPLY)
            .min(u64::from(compose::REPLY));
    let Some(_slot) = run.model_slot().await else {
        return Ok(None);
    };
    let Some(_reservation) = run.purse.reserve(likely, true) else {
        return Ok(None);
    };
    if !run
        .purse
        .has_room(Phase::Reduce, purse::tokens(characters, compose::REPLY) * 2)
    {
        return Ok(None);
    }
    let prompt = format!("{INSTRUCTIONS}{}", compose::INSTRUCTIONS);
    let written = crate::model::exchange(
        &model.reading_endpoint(run.reasons),
        crate::model::Limits {
            max_tokens: compose::REPLY,
            timeout: std::time::Duration::from_secs(150),
            max_request: 1024 * 1024,
            max_response: 1024 * 1024,
        },
        (&prompt, crate::model::schema::strict_for::<Draft>()),
        input,
        |draft| checked(draft, ask, ran),
        Some(run.purse.meter(Phase::Reduce)),
    )
    .await;
    match written {
        Ok(written) => written.outcome.map_err(|problem| {
            run.stop_model();
            AppError::configuration(problem)
        }),
        Err(failed) if purse::unsent(&failed) => Ok(None),
        Err(failed) => {
            run.stop_model();
            Err(failed.error)
        }
    }
}

#[cfg(test)]
mod tests;
