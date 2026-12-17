//! A reading budget may precede the extraction that selects its chats.
//! Price that case from the extraction's possible input chats, never an
//! unfiltered search. Execution waits for the actual selection and rebuilds
//! its smaller pool. A resolved selection reuses one snapshot for both.
use super::{
    pool::{self, Pool},
    sample,
};
use crate::AppError;
use crate::analytics::ChatRef;
use crate::core::questions::{
    answer::{Item, StepResult, StepState},
    plan::{Method, Plan, Step},
    run::{Run, chats},
    steps::Ask,
};

pub(super) async fn pool(
    run: &mut Run<'_>,
    ask: &Ask<'_>,
    step: &Step,
    done: &[StepResult],
    preview: bool,
) -> Result<Pool, AppError> {
    let (pinned, provisional) = selection(ask.plan, step, done, preview)?;
    if provisional {
        if matches!(step.method, Method::ReadSearch { sample: true, .. }) {
            return sample::pool(run, ask, pinned).await;
        }
        // chats() returns at most 200, enough to reach either reading cap
        // (36) or testing cap (160). Each chat has at least one candidate,
        // including the whole-chat fallback when boundaries are absent.
        return pool::build(
            run,
            ask.question,
            &ask.plan.subqueries,
            &step.method,
            pinned,
            200,
        )
        .await;
    }
    let cached = std::sync::Arc::clone(&run.reading_pool);
    cached
        .get_or_try_init(|| async {
            if matches!(step.method, Method::ReadSearch { sample: true, .. }) {
                sample::pool(run, ask, pinned).await
            } else {
                pool::build(
                    run,
                    ask.question,
                    &ask.plan.subqueries,
                    &step.method,
                    pinned,
                    pool::chats_read(&step.method),
                )
                .await
            }
        })
        .await
        .cloned()
}

fn selection(
    plan: &Plan,
    step: &Step,
    done: &[StepResult],
    preview: bool,
) -> Result<(Option<Vec<ChatRef>>, bool), AppError> {
    let Some(id) = step.method.reads().first().copied() else {
        return Ok((None, false));
    };
    let provisional = !done.iter().any(|found| found.id == id);
    if provisional && !preview {
        return Err(AppError::internal(
            "reading chats requires its input step to finish",
        ));
    }
    let items = possible(plan, done, id, 0)?;
    let mut pinned = chats(&items);
    if !provisional && let Method::ReadChats { chats, .. } = step.method {
        pinned.truncate(chats as usize);
    }
    Ok((Some(pinned), provisional))
}

fn possible(
    plan: &Plan,
    done: &[StepResult],
    id: &str,
    depth: usize,
) -> Result<Vec<Item>, AppError> {
    if let Some(found) = done.iter().find(|found| found.id == id) {
        return if matches!(found.state, StepState::Done | StepState::Yours) {
            Ok(found.items.clone())
        } else {
            Err(AppError::configuration(
                "The chat selection did not finish; no chats were read.",
            ))
        };
    }
    if depth < super::super::plan::MAX_STEPS
        && let Some(Step {
            method: Method::Extract { of, .. },
            ..
        }) = plan.steps.iter().find(|step| step.id == id)
    {
        let mut items = Vec::new();
        for input in of {
            items.extend(possible(plan, done, input, depth + 1)?);
        }
        return Ok(items);
    }
    Err(AppError::internal(
        "the reading budget's chat selection is unavailable",
    ))
}

#[cfg(test)]
mod tests;
