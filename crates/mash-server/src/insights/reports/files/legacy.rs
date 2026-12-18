//! Validate then discard old materializations without canonical numeric coercion.
use super::super::{Error, Result, Work};
use crate::insights::{
    budget,
    chart_metadata::{self, numbers::Scalar, objects},
};
use mash_protocol::{analytics::Column, insights::Chart};
use serde::Deserialize;
use serde_json::value::RawValue;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QueryResult {
    #[serde(deserialize_with = "objects::many")]
    columns: Vec<Column>,
    rows: Vec<Vec<Scalar>>,
    #[serde(default)]
    truncated: bool,
    provenance: chart_metadata::Provenance,
    #[serde(default, deserialize_with = "crate::insights::chart_wire::optional")]
    visualization: Option<Chart>,
    #[serde(default)]
    warnings: Vec<String>,
}

pub(in crate::insights) fn query(raw: &RawValue, work: &Work<'_>) -> Result<bool> {
    work.check()?;
    budget::records(raw.get().as_bytes(), work.max_bytes).map_err(|refusal| match refusal {
        budget::Refusal::Invalid => invalid(),
        budget::Refusal::TooLarge => super::super::topics::Error::Budget.into(),
    })?;
    let mut decoder = serde_json::Deserializer::from_str(raw.get());
    let result: QueryResult = objects::one(&mut decoder).map_err(|_| invalid())?;
    result.provenance.validate().map_err(|()| invalid())?;
    // Fields are deliberately validated, never adopted as current results.
    let QueryResult {
        columns,
        rows,
        truncated,
        provenance,
        visualization,
        warnings,
    } = result;
    let query = matches!(provenance, chart_metadata::Provenance::Query(_));
    drop((
        columns,
        rows,
        truncated,
        provenance,
        visualization,
        warnings,
    ));
    work.check()?;
    Ok(query)
}

fn invalid() -> Error {
    Error::InvalidReport("The saved report format is unsupported.")
}

pub(super) fn saved(
    raw: &[u8],
    work: &Work<'_>,
) -> Result<mash_protocol::insights::reports::Saved> {
    let objects::Fields(mut fields) = serde_json::from_slice(raw).map_err(|_| invalid())?;
    if let Some(result) = fields.get("result").filter(|raw| raw.get() != "null") {
        let objects::Fields(payload) = serde_json::from_str(result.get()).map_err(|_| invalid())?;
        if payload.contains_key("columns") {
            query(result, work)?;
        } else {
            let result: mash_protocol::insights::analysis_result::Result =
                serde_json::from_str(result.get()).map_err(|_| invalid())?;
            if !matches!(
                result,
                mash_protocol::insights::analysis_result::Result::Topics {
                    format_version: 1,
                    ..
                } | mash_protocol::insights::analysis_result::Result::Clusters {
                    format_version: 1,
                    ..
                }
            ) {
                return Err(invalid());
            }
        }
        fields.insert(
            "result".into(),
            serde_json::from_str("null").map_err(|_| invalid())?,
        );
    }
    mash_protocol::insights::reports::Saved::deserialize(serde::de::value::MapDeserializer::<
        _,
        serde_json::Error,
    >::new(fields.into_iter()))
    .map_err(|_| invalid())
}
