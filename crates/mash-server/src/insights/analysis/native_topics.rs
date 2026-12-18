//! Fitted topics on the canonical request's admitted blocking worker.
use super::{
    super::dispatch::{self, Code},
    prepare::Prepared,
    presentation, semantic, topics, topics_result,
};
use mash_protocol::insights::{
    analysis::{EmbeddingBatch, Options},
    analysis_result::Result as AnalysisResult,
};

pub(super) fn fit(
    prepared: Prepared,
    options: &Options,
    embedding: Option<&EmbeddingBatch>,
    work: &topics::Work<'_>,
    timeout: Code,
) -> Result<AnalysisResult, Vec<u8>> {
    let mut random = [0_u8; 16];
    getrandom::fill(&mut random).map_err(|_| {
        dispatch::failure(Code::WorkerFailed, "Unable to identify this analysis run.")
    })?;
    let id = random
        .iter()
        .fold(String::with_capacity(32), |mut id, byte| {
            use std::fmt::Write as _;
            // Writing to String cannot fail.
            let _ = write!(id, "{byte:02x}");
            id
        });
    let run = topics_result::Run {
        executed_at: jiff::Timestamp::now().to_string(),
        id,
    };
    let result = if !options.controls.categories.is_empty() {
        supplied(prepared, options, embedding, run, work, timeout)?
    } else if options.controls.focus.is_some() {
        use topics_result::focused::Failure;
        topics_result::focused::lexical(prepared, options.clone(), embedding, run, work).map_err(
            |error| match error {
                Failure::Work(error) => super::work_failure(error, timeout),
                Failure::Semantic(error) => semantic_failure(&error, timeout),
                Failure::Lexical(error) => failure(&error, timeout),
                Failure::Empty => failure(&topics_result::Failure::Empty, timeout),
            },
        )?
    } else {
        topics_result::lexical(prepared, options.clone(), run, work)
            .map_err(|error| failure(&error, timeout))?
    };
    let remaining_work = super::reserve_batch(embedding, work)
        .map_err(|error| super::work_failure(error, timeout))?;
    presentation::with_presentation(&result, None, &remaining_work).map_err(|error| match error {
        presentation::Error::Work(error) => super::work_failure(error, timeout),
        presentation::Error::ResponseBudget => dispatch::failure(
            Code::ResultTooLarge,
            "Analysis response exceeds its byte budget.",
        ),
        presentation::Error::TimelineTooLarge => dispatch::failure(
            Code::TimelineTooLarge,
            "The timeline exceeds 10000 periods or phases. Choose a wider interval or a narrower date selection.",
        ),
        other => dispatch::failure(Code::InvalidRequest, &other.to_string()),
    })
}

fn supplied(
    prepared: Prepared,
    options: &Options,
    embedding: Option<&EmbeddingBatch>,
    run: topics_result::Run,
    work: &topics::Work<'_>,
    timeout: Code,
) -> Result<AnalysisResult, Vec<u8>> {
    use topics_result::categories::Failure;
    if prepared.units.is_empty() {
        return Err(failure(&topics_result::Failure::Empty, timeout));
    }
    let batch =
        embedding.ok_or_else(|| semantic_failure(&semantic::Error::EmbeddingsRequired, timeout))?;
    topics_result::categories::supplied(prepared, options.clone(), batch, run, work).map_err(
        |error| match error {
            Failure::Work(error) => failure(&topics_result::Failure::Work(error), timeout),
            Failure::Empty => failure(&topics_result::Failure::Empty, timeout),
            Failure::Semantic(error) => semantic_failure(&error, timeout),
        },
    )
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

fn failure(error: &topics_result::Failure, timeout: Code) -> Vec<u8> {
    use topics::discover::DiscoverError;
    use topics_result::Failure;
    match error {
        Failure::Work(error) | Failure::Fit(DiscoverError::Numerical(error)) => {
            if *error == topics::Error::Invalid("no_vocabulary") {
                dispatch::failure(
                    Code::NoVocabulary,
                    "The selection has no usable words; include more dialogue.",
                )
            } else {
                super::work_failure(*error, timeout)
            }
        }
        Failure::Empty => dispatch::failure(
            Code::EmptyAnalysis,
            "The selection contains no usable dialogue.",
        ),
        Failure::AutomaticCount => {
            dispatch::failure(Code::TopicCount, "Automatic topic count requires BERTopic.")
        }
        Failure::Fit(DiscoverError::TopicCount { maximum }) => dispatch::failure(
            Code::TopicCount,
            &format!("Choose between 1 and {maximum} topics for this selection."),
        ),
        Failure::Fit(DiscoverError::EmptyComponents) => dispatch::failure(
            Code::TopicCount,
            "This topic count produced empty themes. Choose fewer topics or include more varied dialogue.",
        ),
        Failure::Semantic | Failure::Fit(DiscoverError::UnsupportedAlgorithm) => dispatch::failure(
            Code::InvalidOptions,
            "This request needs semantic topic analysis.",
        ),
    }
}
