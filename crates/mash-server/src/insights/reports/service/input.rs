//! Bounded old-operation decoding into actual shared owning fields.
mod query;
mod records;
mod result;
use super::{Claim, Error, Result, Work, analysis, capacity, remaining};
use crate::insights::{analysis_input, budget, chart_metadata::objects::Fields};
use mash_protocol::insights::reports::Action;
use serde::Deserialize;
use serde_json::value::RawValue;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::insights) enum Operation {
    Report,
    ReportInspect,
}

pub(in crate::insights) struct Request {
    pub(in crate::insights) operation: Operation,
    pub(in crate::insights) action: Action,
    pub(in crate::insights) query_result: Option<result::Input>,
    pub(in crate::insights) resolved_query: Option<query::Input>,
    pub(in crate::insights) resolved_revision: Option<i128>,
    pub(in crate::insights) resolved_analysis: Option<analysis::Options>,
    pub(in crate::insights) claim: Option<Claim>,
    pub(in crate::insights) embedding_batch: Option<analysis::EmbeddingBatch>,
}

fn optional<'a, T>(
    fields: &'a Fields<'a>,
    name: &str,
    decode: impl FnOnce(&'a RawValue) -> Result<T>,
) -> Result<Option<T>> {
    fields
        .0
        .get(name)
        .filter(|raw| raw.get() != "null")
        .map(|raw| decode(raw))
        .transpose()
}

fn typed<T: serde::de::DeserializeOwned>(raw: &RawValue) -> Result<T> {
    serde_json::from_str(raw.get()).map_err(|_| Error::InvalidRequest)
}

pub(in crate::insights) fn decode(body: &[u8], work: &Work<'_>) -> Result<Request> {
    let child = remaining(work, body.len())?;
    budget::records(body, child.max_bytes).map_err(|failure| match failure {
        budget::Refusal::Invalid => Error::InvalidRequest,
        budget::Refusal::TooLarge => super::topics::Error::Budget.into(),
    })?;
    let fields: Fields<'_> = serde_json::from_slice(body).map_err(|_| Error::InvalidRequest)?;
    let operation = fields
        .0
        .get("operation")
        .ok_or(Error::InvalidRequest)
        .and_then(|raw| typed(raw))?;
    let inspect = matches!(operation, Operation::ReportInspect);
    if fields.0.keys().any(|key| {
        if inspect {
            !matches!(key.as_str(), "operation" | "request")
        } else {
            !matches!(
                key.as_str(),
                "operation"
                    | "request"
                    | "query_result"
                    | "resolved_query"
                    | "resolved_revision"
                    | "resolved_analysis"
                    | "dataset"
                    | "embedding_batch"
            )
        }
    }) {
        return Err(Error::InvalidRequest);
    }
    records::envelope(&fields, &child)?;
    let request = fields
        .0
        .get("request")
        .ok_or(Error::InvalidRequest)
        .and_then(|raw| typed(raw))?;
    let resolved_analysis = optional(&fields, "resolved_analysis", |raw| {
        analysis_input::options::decode(raw).map_err(|_| Error::InvalidRequest)
    })?;
    let query_result = optional(&fields, "query_result", |raw| result::decode(raw, &child))?;
    let resolved_query = optional(&fields, "resolved_query", |raw| query::decode(raw, &child))?;
    let resolved_revision = optional(&fields, "resolved_revision", typed)?;
    let embedding_batch: Option<analysis::EmbeddingBatch> =
        optional(&fields, "embedding_batch", typed)?;
    if let Some(batch) = &embedding_batch
        && (!(1..=65536).contains(&batch.dimensions)
            || batch
                .vectors
                .iter()
                .any(|row| row.values.iter().any(|value| !value.is_finite())))
    {
        return Err(Error::InvalidRequest);
    }
    let mut result = Request {
        operation,
        action: request,
        query_result,
        resolved_query,
        resolved_revision,
        resolved_analysis,
        claim: None,
        embedding_batch,
    };
    let held = capacity::request(&result, &child)?;
    let child = remaining(&child, held)?;
    if let Some(raw) = fields.0.get("dataset").filter(|raw| raw.get() != "null") {
        let mut decoder = serde_json::Deserializer::from_str(raw.get());
        let dataset =
            analysis_input::records::dataset(&mut decoder).map_err(|_| Error::InvalidRequest)?;
        result.claim = Some(Claim::new(dataset, &child)?);
    }
    super::super::validate(&result.action, &child)?;
    work.allocation(capacity::request(&result, work)?.saturating_add(body.len()))?;
    Ok(result)
}
