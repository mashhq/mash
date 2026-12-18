//! The old operation's defaults at ingress; canonical models stay shared.
mod embedding;
mod options;
mod records;
#[cfg(test)]
mod tests;

use super::{
    budget,
    chart_metadata::objects::Fields,
    dispatch::{self, Code},
    source::Claim,
};
use mash_protocol::{
    analytics::Dataset,
    insights::analysis::{EmbeddingBatch, Options, TopicAlgorithm},
};
use serde::Deserialize;
use serde_json::value::RawValue;

pub(super) struct Input {
    pub(super) options: Options,
    pub(super) claim: Option<Claim>,
    pub(super) nodes: Option<Vec<String>>,
    pub(super) embedding: Option<std::sync::Arc<EmbeddingBatch>>,
}

pub(super) fn decode(
    body: &[u8],
    work: &super::analysis::topics::Work<'_>,
) -> Result<Option<Input>, Vec<u8>> {
    #[derive(Deserialize)]
    struct Probe<'a> {
        #[serde(borrow)]
        request: &'a RawValue,
        #[serde(default, borrow)]
        embedding_batch: Option<&'a RawValue>,
    }
    #[derive(Deserialize)]
    struct Action<'a> {
        #[serde(borrow)]
        action: &'a RawValue,
    }
    let Ok(probe) = serde_json::from_slice::<Probe<'_>>(body) else {
        return Ok(None);
    };
    let Ok(action) = serde_json::from_str::<Action<'_>>(probe.request.get()) else {
        return Ok(None);
    };
    let action = dispatch::tag(action.action, "reflection".len())
        .map_err(|()| dispatch::invalid_request())?;
    if action != "prepare" && action != "topics" {
        return Ok(None);
    }
    match budget::records(body, budget::DECODED_BYTES) {
        Ok(()) => {}
        Err(budget::Refusal::Invalid) => return Err(dispatch::invalid_request()),
        Err(budget::Refusal::TooLarge) => {
            return Err(dispatch::failure(
                Code::InputTooLarge,
                "Analysis decoded allocation estimate exceeds 512 MiB; use a smaller selection.",
            ));
        }
    }
    if action == "topics" {
        let options = options::decode(probe.request)?;
        // Categories and focused lexical fits have genuine native consumers.
        // BERTopic and unused lexical batch metadata still use the old runtime.
        if options.controls.categories.is_empty()
            && (matches!(options.controls.topic_algorithm, TopicAlgorithm::Bertopic)
                || (options.controls.focus.is_none() && probe.embedding_batch.is_some()))
        {
            return Ok(None);
        }
    }
    decoded(body, work).map(Some)
}

fn decoded(body: &[u8], work: &super::analysis::topics::Work<'_>) -> Result<Input, Vec<u8>> {
    let Fields(fields) = serde_json::from_slice(body).map_err(|_| dispatch::invalid_request())?;
    if fields.keys().any(|field| {
        !matches!(
            field.as_str(),
            "operation" | "dataset" | "nodes" | "request" | "embedding_batch"
        )
    }) {
        return Err(dispatch::invalid_request());
    }
    let options = options::decode(
        fields
            .get("request")
            .ok_or_else(dispatch::invalid_request)?,
    )?;
    let embedding = fields
        .get("embedding_batch")
        .map(|raw| embedding::decode(raw))
        .transpose()?
        .flatten();
    // Prepare validates but does not retain an unused inference result.
    let embedding = if options.action == mash_protocol::insights::analysis::Action::Prepare {
        None
    } else {
        embedding.map(std::sync::Arc::new)
    };
    let nodes: Option<Vec<String>> = fields
        .get("nodes")
        .map(|raw| serde_json::from_str(raw.get()))
        .transpose()
        .map_err(|_| dispatch::invalid_request())?
        .flatten();
    if nodes.as_ref().is_some_and(|nodes| nodes.len() > 1024) {
        return Err(dispatch::invalid_request());
    }
    let claim = if let Some(raw) = fields.get("dataset") {
        if fields.contains_key("nodes") {
            return Err(dispatch::invalid_request());
        }
        let mut decoder = serde_json::Deserializer::from_str(raw.get());
        let dataset: Dataset =
            records::dataset(&mut decoder).map_err(|_| dispatch::invalid_request())?;
        Some(
            Claim::new(dataset, work)
                .map_err(|error| super::analysis::work_failure(error, Code::Deadline))?,
        )
    } else {
        None
    };
    Ok(Input {
        options,
        claim,
        nodes,
        embedding,
    })
}
