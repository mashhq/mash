//! Execute ready steps, without a wave barrier between independent lookups.
//! The caller prices the model pass only after free evidence is available.
//! Each in-flight step owns its scratch result but shares handles and meters.
use super::answer::{StepResult, StepState};
use super::plan::{Method, Step};
use super::run::{Run, merge};
use super::steps::{self, Ask, Ran};
use futures_util::{StreamExt, stream::FuturesUnordered};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

const CONCURRENCY: usize = 4;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pass {
    Lookups,
    Model,
}

impl Pass {
    fn contains(self, method: &Method) -> bool {
        matches!(method.rung(), 3 | 4) == (self == Self::Model)
    }
}

/// A checked dependency may run only after all inputs finished successfully.
/// Caller-owned extraction is ready evidence too; failed or waiting inputs
/// must never turn a filtered lookup into an unfiltered one.
fn ready(method: &Method, done: &[StepResult]) -> Option<bool> {
    let inputs: Option<Vec<_>> = method
        .reads()
        .into_iter()
        .map(|id| done.iter().find(|step| step.id == id))
        .collect();
    inputs.map(|inputs| {
        inputs
            .iter()
            .all(|step| matches!(step.state, StepState::Done | StepState::Yours))
    })
}

/// Identical methods in the same question have the same scope and inputs.
/// An alias waits for its first execution, including when both become ready
/// together. A failed result is reused too, never automatically retried.
fn originals(steps: &[Step]) -> Vec<usize> {
    let mut seen = BTreeMap::new();
    steps
        .iter()
        .enumerate()
        .map(|(index, step)| match serde_json::to_string(&step.method) {
            Ok(key) => *seen.entry(key).or_insert(index),
            Err(_) => index,
        })
        .collect()
}

fn skipped(step: &Step, reason: &str) -> StepResult {
    let mut result = steps::begun(step);
    result.state = StepState::Skipped;
    result.reason = Some(reason.to_owned());
    result
}

pub(super) async fn run(run: &Run<'_>, ask: &Ask<'_>, ran: &mut Ran, pass: Pass) {
    let plan = &ask.plan.steps;
    let originals = originals(plan);
    let mut remaining: BTreeSet<usize> = plan
        .iter()
        .enumerate()
        .filter(|(_, step)| {
            pass.contains(&step.method) && !ran.steps.iter().any(|done| done.id == step.id)
        })
        .map(|(index, _)| index)
        .collect();
    let mut running = FuturesUnordered::new();
    let mut stopped = false;
    while !remaining.is_empty() || !running.is_empty() {
        for index in remaining.clone() {
            let step = &plan[index];
            let readiness = ready(&step.method, &ran.steps);
            let reason = if stopped {
                Some("An earlier model request failed; nothing was retried.")
            } else if readiness == Some(false) {
                Some("An input step did not finish; this dependent step was not run.")
            } else {
                None
            };
            if let Some(reason) = reason {
                let result = skipped(step, reason);
                run.progress.completed(&result);
                ran.steps.push(result);
                remaining.remove(&index);
                continue;
            }
            if readiness.is_none() {
                continue;
            }
            if originals[index] != index {
                let original = &plan[originals[index]];
                if let Some(found) = ran.steps.iter().find(|done| done.id == original.id) {
                    let mut reused = found.clone();
                    reused.id.clone_from(&step.id);
                    reused.proxy.clone_from(&step.proxy);
                    reused.elapsed_ms = 0;
                    // This step reused evidence; it sent no additional tokens.
                    reused.input_tokens = 0;
                    reused.output_tokens = 0;
                    run.progress.completed(&reused);
                    ran.steps.push(reused);
                    remaining.remove(&index);
                }
                continue;
            }
            if running.len() < CONCURRENCY {
                running.push(one(run.fork(), ask, step, ran.steps.clone(), pass));
                remaining.remove(&index);
            }
        }
        if let Some(mut found) = running.next().await {
            stopped |= pass == Pass::Model
                && run.model.is_some()
                && found
                    .steps
                    .iter()
                    .any(|step| step.state == StepState::Failed);
            ran.steps.append(&mut found.steps);
            merge(&mut ran.coverage, found.coverage);
            if ran.revision.is_none() {
                ran.revision = found.revision;
            }
            ran.unrecorded.append(&mut found.unrecorded);
            if found.annotate.is_some() {
                ran.annotate = found.annotate;
            }
        } else if !remaining.is_empty() {
            // Validation rejects cycles and missing inputs. Still fail closed
            // if a caller ever supplies an incomplete execution state.
            for index in std::mem::take(&mut remaining) {
                let result = skipped(&plan[index], "An input step is unavailable.");
                run.progress.completed(&result);
                ran.steps.push(result);
            }
        }
    }
}

async fn one(
    mut run: Run<'_>,
    ask: &Ask<'_>,
    step: &Step,
    done: Vec<StepResult>,
    pass: Pass,
) -> Ran {
    let started = Instant::now();
    run.progress.step(&step.id, super::progress::State::Running);
    let mut found = Ran {
        steps: done,
        ..Ran::default()
    };
    let mut result = steps::begun(step);
    let outcome = match pass {
        Pass::Lookups => steps::cheap(&mut run, step, &mut found, &mut result).await,
        Pass::Model => steps::costly_step(&mut run, ask, step, &mut found, &mut result).await,
    };
    if let Err(error) = outcome {
        result.state = StepState::Failed;
        result.reason = Some(error.error.message);
    }
    steps::finish(&mut result, started);
    run.progress.completed(&result);
    found.steps = vec![result];
    found
}
