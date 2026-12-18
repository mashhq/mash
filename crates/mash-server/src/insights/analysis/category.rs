//! Shared typed supplied-category attempt, prior to transport or saved-report completion.
pub(super) mod retained;
use super::{native_topics, prepare, reserve_batch, source, topics};
use crate::insights::dispatch::{self, Code};
use mash_protocol::{
    analytics::Dataset,
    insights::{
        analysis::{AnalysisPresentation, EmbeddingBatch, Options},
        analysis_result::Result as AnalysisResult,
    },
};

pub(super) enum Attempt {
    Complete(Box<AnalysisResult>),
    Rejected(Vec<u8>),
    Mismatch(Box<source::Claim>),
}

pub(super) fn attempt(
    mut data: Dataset,
    claim: Option<source::Claim>,
    options: &Options,
    batch: Option<&EmbeddingBatch>,
    presentation: Option<&AnalysisPresentation>,
    work: &topics::Work<'_>,
    timeout: Code,
) -> Attempt {
    let remaining = match reserve_batch(batch, work) {
        Ok(work) => work,
        Err(error) => return Attempt::Rejected(super::work_failure(error, timeout)),
    };
    let external = match crate::insights::reports::service::options_bytes(options, &remaining) {
        Ok(bytes) => bytes,
        Err(crate::insights::reports::Error::Work(error)) => {
            return Attempt::Rejected(super::work_failure(error, timeout));
        }
        Err(_) => return Attempt::Rejected(super::work_failure(topics::Error::Budget, timeout)),
    };
    let fit_work = topics::Work {
        max_bytes: remaining.max_bytes.saturating_sub(external),
        ..remaining
    };
    if let Some(claim) = claim {
        let held = match claim.retained_bytes(&fit_work) {
            Ok(bytes) => bytes,
            Err(error) => return Attempt::Rejected(super::work_failure(error, timeout)),
        };
        let matching = topics::Work {
            max_bytes: fit_work.max_bytes.saturating_sub(held),
            ..fit_work
        };
        match claim.matches(&mut data, &matching) {
            Ok(false) => return Attempt::Mismatch(Box::new(claim)),
            Err(source::Failure::Changed) => {
                return Attempt::Rejected(dispatch::failure(
                    Code::SourceChanged,
                    "History changed before analysis. Run it again for current results.",
                ));
            }
            Err(source::Failure::Work(error)) => {
                return Attempt::Rejected(super::work_failure(error, timeout));
            }
            Ok(true) => {}
        }
    }
    let prepared = match prepare::prepare(&data, options, &fit_work) {
        Ok(prepared) => prepared,
        Err(error) => return Attempt::Rejected(super::failure(&error, timeout)),
    };
    drop(data);
    let fit_work = topics::Work {
        max_bytes: work.max_bytes.saturating_sub(external),
        ..*work
    };
    match native_topics::fit(prepared, options, batch, presentation, &fit_work, timeout) {
        Ok(result) => Attempt::Complete(Box::new(result)),
        Err(error) => Attempt::Rejected(error),
    }
}

pub(super) fn encoded(
    data: Dataset,
    claim: Option<source::Claim>,
    options: &Options,
    batch: Option<&EmbeddingBatch>,
    work: &topics::Work<'_>,
    timeout: Code,
) -> super::Attempt {
    match attempt(data, claim, options, batch, None, work, timeout) {
        Attempt::Rejected(error) => super::Attempt::Rejected(error),
        Attempt::Mismatch(claim) => super::Attempt::Mismatch(claim),
        Attempt::Complete(result) => {
            let remaining = match reserve_batch(batch, work) {
                Ok(work) => work,
                Err(error) => return super::Attempt::Rejected(super::work_failure(error, timeout)),
            };
            let held = match retained::bytes(&result, &remaining) {
                Ok(held) => held,
                Err(error) => return super::Attempt::Rejected(super::work_failure(error, timeout)),
            };
            let options =
                match crate::insights::reports::service::options_bytes(options, &remaining) {
                    Ok(bytes) => bytes,
                    Err(crate::insights::reports::Error::Work(error)) => {
                        return super::Attempt::Rejected(super::work_failure(error, timeout));
                    }
                    Err(_) => {
                        return super::Attempt::Rejected(super::work_failure(
                            topics::Error::Budget,
                            timeout,
                        ));
                    }
                };
            let remaining = topics::Work {
                max_bytes: remaining
                    .max_bytes
                    .saturating_sub(held)
                    .saturating_sub(options),
                ..remaining
            };
            match super::output::encode(&result, &remaining, timeout) {
                Ok(bytes) => super::Attempt::Complete(bytes),
                Err(error) => super::Attempt::Rejected(error),
            }
        }
    }
}
