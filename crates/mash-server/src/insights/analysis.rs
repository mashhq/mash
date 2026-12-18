//! Canonical preparation under one admitted request.
#[cfg(test)]
mod admission_tests;
mod category;
#[cfg(test)]
mod clusters;
#[cfg(test)]
mod density;
#[cfg(test)]
mod kmeans;
mod native_topics;
pub(in crate::insights) mod output;
pub(in crate::insights) mod prepare;
mod presentation;
#[cfg(test)]
mod projection;
mod qualification;
pub(in crate::insights) mod report;
mod selectors;
mod semantic;
mod terms;
pub(super) mod topics;
mod topics_result;

use super::{
    analysis_input::Input,
    budget,
    dispatch::{self, Code},
    source,
};
use crate::{ApiError, App, Identity, usage::Asking, window::Client};
use mash_protocol::{
    analytics::{Dataset, SourceQuery},
    insights::analysis::{Action, Options},
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::OwnedSemaphorePermit;

pub(super) struct Cancellation(pub(super) Arc<AtomicBool>);
impl Drop for Cancellation {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the admitted request's authority and deadline remain explicit"
)]
pub(super) async fn run(
    app: &App,
    identity: &Identity,
    client: Option<&Client>,
    asking: Asking,
    input: Input,
    permit: OwnedSemaphorePermit,
    transport_deadline: Instant,
    cancelled: Arc<AtomicBool>,
) -> Result<Vec<u8>, ApiError> {
    let request_deadline =
        Instant::now() + Duration::from_millis(u64::from(input.options.limits.timeout_ms));
    let deadline = request_deadline.min(transport_deadline);
    let code = if transport_deadline < request_deadline {
        Code::Deadline
    } else {
        Code::AnalysisTimeout
    };
    let result = tokio::time::timeout(
        deadline.saturating_duration_since(Instant::now()),
        execute(
            app, identity, client, asking, input, permit, deadline, cancelled, code,
        ),
    )
    .await;
    match result {
        Ok(result) => result,
        Err(_) => Ok(dispatch::failure(
            code,
            "Analysis exceeded its execution deadline.",
        )),
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one admitted request's explicit authority and work bounds"
)]
async fn execute(
    app: &App,
    identity: &Identity,
    client: Option<&Client>,
    asking: Asking,
    input: Input,
    mut permit: OwnedSemaphorePermit,
    deadline: Instant,
    cancelled: Arc<AtomicBool>,
    timeout_code: Code,
) -> Result<Vec<u8>, ApiError> {
    let options = Arc::new(input.options);
    let embedding = input.embedding;
    let mut claim = input.claim;
    let first = if let Some(claim) = &claim {
        claim.query()
    } else {
        let selection = match selectors::direct(&options) {
            Ok(selection) => selection,
            Err(message) => return Ok(dispatch::failure(Code::InvalidOptions, message)),
        };
        SourceQuery {
            nodes: input.nodes,
            selection: Some(selection),
        }
    };
    let nodes = first.nodes.clone();
    let projected = claim.as_ref().and_then(|claim| {
        claim.projected(match options.text {
            mash_protocol::insights::analysis::Text::User => mash_protocol::analytics::Text::User,
            mash_protocol::insights::analysis::Text::Dialogue => {
                mash_protocol::analytics::Text::Dialogue
            }
        })
    });
    let mut query = Some(first);
    let mut second = projected;
    while let Some(selected) = query.take() {
        let canonical = match source::read(app, identity, client, asking.clone(), &selected).await {
            Ok(data) => data,
            Err(error) => return Ok(source_failure(&error)),
        };
        let expected = canonical.source_revision.clone();
        let request = options.clone();
        let signal = cancelled.clone();
        let batch = embedding.clone();
        let Some((attempt, returned)) = dispatch::task(
            permit,
            deadline.saturating_duration_since(Instant::now()),
            move || {
                if matches!(request.action, Action::Topics | Action::Clusters) {
                    return category::encoded(
                        canonical,
                        claim,
                        &request,
                        batch.as_deref(),
                        &topics::Work {
                            deadline,
                            cancelled: &signal,
                            max_bytes: budget::DECODED_BYTES,
                        },
                        timeout_code,
                    );
                }
                attempt(
                    canonical,
                    claim,
                    &request,
                    &topics::Work {
                        deadline,
                        cancelled: &signal,
                        max_bytes: budget::DECODED_BYTES,
                    },
                    timeout_code,
                )
            },
        )
        .await?
        else {
            return Ok(dispatch::failure(
                timeout_code,
                "Analysis exceeded its execution deadline.",
            ));
        };
        permit = returned;
        match attempt {
            Attempt::Complete(answer) => {
                #[cfg(test)]
                if let Some(pause) = &app.prepare_pause {
                    pause.arrived.notify_one();
                    pause.resume.notified().await;
                }
                if let Err(error) = source::current(app, identity, nodes, &expected).await {
                    return Ok(source_failure(&error));
                }
                return Ok(answer);
            }
            Attempt::Rejected(error) => return Ok(error),
            Attempt::Mismatch(returned) => {
                claim = Some(*returned);
                query = second.take();
            }
        }
    }
    Ok(dispatch::failure(
        Code::InvalidDataset,
        "Analytical dataset does not match canonical history.",
    ))
}

fn reserve_batch<'a>(
    embedding: Option<&mash_protocol::insights::analysis::EmbeddingBatch>,
    work: &topics::Work<'a>,
) -> topics::Result<topics::Work<'a>> {
    let retained = embedding.map_or(Ok(0), |batch| semantic::batch_bytes(batch, work))?;
    work.check()?;
    Ok(topics::Work {
        max_bytes: work
            .max_bytes
            .checked_sub(retained)
            .ok_or(topics::Error::Budget)?,
        ..*work
    })
}

enum Attempt {
    Complete(Vec<u8>),
    Rejected(Vec<u8>),
    Mismatch(Box<source::Claim>),
}

fn attempt(
    mut data: Dataset,
    claim: Option<source::Claim>,
    options: &Options,
    work: &topics::Work<'_>,
    timeout: Code,
) -> Attempt {
    if let Some(claim) = claim {
        match claim.matches(&mut data, work) {
            Ok(false) => return Attempt::Mismatch(Box::new(claim)),
            Err(source::Failure::Changed) => {
                return Attempt::Rejected(dispatch::failure(
                    Code::SourceChanged,
                    "History changed before analysis. Run it again for current results.",
                ));
            }
            Err(source::Failure::Work(error)) => {
                return Attempt::Rejected(work_failure(error, timeout));
            }
            Ok(true) => {}
        }
    }
    let prepared = match prepare::prepare(&data, options, work) {
        Ok(prepared) => prepared,
        Err(error) => return Attempt::Rejected(failure(&error, timeout)),
    };
    // Preparation owns the selected dialogue and source metadata. Release the
    // canonical corpus before allocating the serialized response.
    drop(data);
    let result = match options.action {
        Action::Prepare => prepared.into_result(),
        Action::Preview => prepared.into_preview(),
        _ => {
            return Attempt::Rejected(dispatch::failure(
                Code::InvalidOptions,
                "Expected a preview or prepare request.",
            ));
        }
    };
    match output::encode(&result, work, timeout) {
        Ok(answer) => Attempt::Complete(answer),
        Err(answer) => Attempt::Rejected(answer),
    }
}

pub(super) fn failure(error: &prepare::Failure, timeout: Code) -> Vec<u8> {
    use prepare::Failure;
    let (code, message) = match error {
        Failure::Work(topics::Error::Cancelled) => (Code::Cancelled, "Analysis was cancelled."),
        Failure::Work(topics::Error::Deadline) => {
            (timeout, "Analysis exceeded its execution deadline.")
        }
        Failure::Work(topics::Error::Budget) => (
            Code::AnalysisBudget,
            "Analysis exceeds its allocation budget.",
        ),
        Failure::Work(topics::Error::Invalid(message)) | Failure::InvalidOptions(message) => {
            (Code::InvalidRequest, *message)
        }
        Failure::InvalidDataset(message) => (Code::InvalidDataset, *message),
        Failure::UnknownSelection => (
            Code::UnknownSelection,
            "An analytical selection is unavailable.",
        ),
        Failure::AnalysisBudget(message) => (Code::AnalysisBudget, message.as_str()),
    };
    dispatch::failure(code, message)
}

pub(super) fn work_failure(error: topics::Error, timeout: Code) -> Vec<u8> {
    failure(&prepare::Failure::Work(error), timeout)
}

pub(in crate::insights) fn source_failure(error: &ApiError) -> Vec<u8> {
    use mash_model::ErrorKind;
    let (code, message) = match error.1.error.kind {
        ErrorKind::SourceChanged => (
            Code::SourceChanged,
            "History changed during analysis. Run it again for current results.",
        ),
        ErrorKind::SchemaIncompatible => (
            Code::SchemaIncompatible,
            "Upgrade Mash on this machine to read the selected history.",
        ),
        ErrorKind::Usage => (
            Code::UnknownSelection,
            "Selected canonical history is unavailable or exceeds its source limits. Narrow the selection.",
        ),
        _ => (
            Code::WorkerFailed,
            "Canonical history was unavailable for this analysis.",
        ),
    };
    dispatch::failure(code, message)
}
