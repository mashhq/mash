//! The old operation's defaults at ingress; canonical models stay shared.
#[cfg(test)]
mod embedding;
pub(in crate::insights) mod options;
pub(in crate::insights) mod records;
#[cfg(test)]
mod tests;

use super::{
    budget,
    chart_metadata::objects::Fields,
    dispatch::{self, Code},
    source::Claim,
};
use mash_protocol::{analytics::Dataset, insights::analysis::Options};
use serde::Deserialize;
use serde_json::value::RawValue;

pub(super) struct Input {
    pub(super) options: Options,
    pub(super) claim: Option<Claim>,
    pub(super) nodes: Option<Vec<String>>,
    #[cfg(test)]
    pub(super) embedding: Option<std::sync::Arc<mash_protocol::insights::analysis::EmbeddingBatch>>,
}

pub(super) fn decode(
    body: &[u8],
    work: &super::analysis::topics::Work<'_>,
) -> Result<Option<Input>, Vec<u8>> {
    #[derive(Deserialize)]
    struct Probe<'a> {
        #[serde(borrow)]
        request: &'a RawValue,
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
    if action != "prepare" && action != "topics" && action != "clusters" {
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
    if action == "topics" || action == "clusters" {
        let options = options::decode(probe.request)?;
        if options.controls.uses_retired_topic_model(options.action) {
            envelope(body)?;
            return Err(dispatch::failure(
                Code::InvalidOptions,
                "NMF and LDA topic fitting has been retired. Existing saved results remain readable.",
            ));
        }
        if options.controls.uses_retired_catalog_fit(options.action) {
            envelope(body)?;
            return Err(dispatch::failure(
                Code::InvalidOptions,
                "Ad-hoc topic and cluster fitting has retired. Read the stored hierarchy through /v1/analytics/topics. Existing saved results keep their original methods and labels.",
            ));
        }
        // Explicit categories remain named analyses, outside the stored catalog.
        #[cfg(test)]
        return decoded(body, work).map(Some);
        #[cfg(not(test))]
        return Ok(None);
    }
    decoded(body, work).map(Some)
}

fn envelope(body: &[u8]) -> Result<Fields<'_>, Vec<u8>> {
    let Fields(fields) = serde_json::from_slice(body).map_err(|_| dispatch::invalid_request())?;
    if fields.keys().any(|field| {
        !matches!(
            field.as_str(),
            "operation" | "dataset" | "nodes" | "request" | "embedding_batch"
        )
    }) {
        return Err(dispatch::invalid_request());
    }
    Ok(Fields(fields))
}

fn decoded(body: &[u8], work: &super::analysis::topics::Work<'_>) -> Result<Input, Vec<u8>> {
    let Fields(fields) = envelope(body)?;
    let options = options::decode(
        fields
            .get("request")
            .ok_or_else(dispatch::invalid_request)?,
    )?;
    if let Some(raw) = fields.get("embedding_batch") {
        embedding(raw)?;
    }
    #[cfg(test)]
    let batch = if options.action == mash_protocol::insights::analysis::Action::Prepare {
        None
    } else {
        fields
            .get("embedding_batch")
            .map(|raw| embedding::decode(raw))
            .transpose()?
            .flatten()
            .map(std::sync::Arc::new)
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
        #[cfg(test)]
        embedding: batch,
    })
}

fn embedding(raw: &RawValue) -> Result<(), Vec<u8>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Batch<'a> {
        #[serde(borrow)]
        vectors: Vec<Vector<'a>>,
        recipe: std::borrow::Cow<'a, str>,
        device: std::borrow::Cow<'a, str>,
        model: std::borrow::Cow<'a, str>,
        dimensions: u32,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Vector<'a> {
        fingerprint: std::borrow::Cow<'a, str>,
        values: Vec<f64>,
    }
    if raw.get() == "null" {
        return Ok(());
    }
    records::object(raw).map_err(|_| dispatch::invalid_request())?;
    let Fields(fields) =
        serde_json::from_str(raw.get()).map_err(|_| dispatch::invalid_request())?;
    if let Some(raw) = fields.get("vectors") {
        let vectors: Vec<&RawValue> =
            serde_json::from_str(raw.get()).map_err(|_| dispatch::invalid_request())?;
        for vector in vectors {
            records::object(vector).map_err(|_| dispatch::invalid_request())?;
        }
    }
    let batch: Batch<'_> =
        serde_json::from_str(raw.get()).map_err(|_| dispatch::invalid_request())?;
    if !(1..=65536).contains(&batch.dimensions) {
        return Err(dispatch::invalid_request());
    }
    // Validate even ignored Prepare embeddings, as the old typed request did.
    let _ = (batch.recipe, batch.device, batch.model);
    for vector in batch.vectors {
        let _ = vector.fingerprint;
        if vector.values.iter().any(|value| !value.is_finite()) {
            return Err(dispatch::invalid_request());
        }
    }
    Ok(())
}
