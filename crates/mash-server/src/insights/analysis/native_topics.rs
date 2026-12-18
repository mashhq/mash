//! Restore the shipped supplied-category consumer; learned discovery stays retired.
use super::{prepare::Prepared, presentation, semantic, topics, topics_result};
use crate::insights::dispatch::{self, Code};
use mash_protocol::insights::{
    analysis::{AnalysisPresentation, EmbeddingBatch, Options},
    analysis_result::Result as AnalysisResult,
};

pub(super) fn fit(
    prepared: Prepared,
    options: &Options,
    embedding: Option<&EmbeddingBatch>,
    presentation: Option<&AnalysisPresentation>,
    work: &topics::Work<'_>,
    timeout: Code,
) -> Result<AnalysisResult, Vec<u8>> {
    if options.controls.categories.is_empty() {
        return Err(dispatch::failure(
            Code::InvalidOptions,
            "Ad-hoc topic and cluster fitting has retired. Read the stored hierarchy through /v1/analytics/topics.",
        ));
    }
    if prepared.units.is_empty() {
        return Err(dispatch::failure(
            Code::EmptyAnalysis,
            "The selection contains no usable dialogue.",
        ));
    }
    let batch =
        embedding.ok_or_else(|| semantic_failure(&semantic::Error::EmbeddingsRequired, timeout))?;
    let mut random = [0_u8; 16];
    getrandom::fill(&mut random).map_err(|_| {
        dispatch::failure(Code::WorkerFailed, "Unable to identify this analysis run.")
    })?;
    let mut id = String::with_capacity(32);
    for byte in random {
        use std::fmt::Write as _;
        let _ = write!(id, "{byte:02x}");
    }
    let run = topics_result::Run {
        executed_at: jiff::Timestamp::now().to_string(),
        id,
    };
    let result = topics_result::categories::supplied(prepared, options.clone(), batch, run, work)
        .map_err(|error| match error {
        topics_result::categories::Failure::Work(error) => super::work_failure(error, timeout),
        topics_result::categories::Failure::Empty => dispatch::failure(
            Code::EmptyAnalysis,
            "The selection contains no usable dialogue.",
        ),
        topics_result::categories::Failure::Semantic(error) => semantic_failure(&error, timeout),
    })?;
    let remaining = super::reserve_batch(embedding, work)
        .map_err(|error| super::work_failure(error, timeout))?;
    self::presentation(&result, presentation, &remaining, timeout)
}

pub(super) fn presentation(
    result: &AnalysisResult,
    supplied: Option<&AnalysisPresentation>,
    work: &topics::Work<'_>,
    timeout: Code,
) -> Result<AnalysisResult, Vec<u8>> {
    presentation::with_presentation(result,supplied,work).map_err(|error|match error {
        presentation::Error::Work(error)=>super::work_failure(error,timeout),
        presentation::Error::ResponseBudget=>dispatch::failure(Code::ResultTooLarge,"Analysis response exceeds its byte budget."),
        presentation::Error::TimelineTooLarge=>dispatch::failure(Code::TimelineTooLarge,"The timeline exceeds 10000 periods or phases. Choose a wider interval or a narrower date selection."),
        other=>dispatch::failure(Code::InvalidRequest,&other.to_string()),
    })
}

fn semantic_failure(error: &semantic::Error, timeout: Code) -> Vec<u8> {
    let code = match error {
        semantic::Error::Work(error) => return super::work_failure(*error, timeout),
        semantic::Error::EmbeddingsRequired => Code::EmbeddingsRequired,
        semantic::Error::InvalidEmbeddings(_) | semantic::Error::MissingGuidance => {
            Code::InvalidEmbeddings
        }
        semantic::Error::InvalidCategory => Code::InvalidCategory,
    };
    dispatch::failure(code, &error.to_string())
}
