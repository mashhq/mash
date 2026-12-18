//! Object-only decoding into the actual inference wire type.
use super::{Fields, dispatch, records};
use mash_protocol::insights::analysis::EmbeddingBatch;
use serde_json::value::RawValue;

pub(super) fn decode(raw: &RawValue) -> Result<Option<EmbeddingBatch>, Vec<u8>> {
    if raw.get() == "null" {
        return Ok(None);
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
    let batch: EmbeddingBatch =
        serde_json::from_str(raw.get()).map_err(|_| dispatch::invalid_request())?;
    if !(1..=65_536).contains(&batch.dimensions)
        || batch
            .vectors
            .iter()
            .any(|vector| vector.values.iter().any(|value| !value.is_finite()))
    {
        return Err(dispatch::invalid_request());
    }
    Ok(Some(batch))
}
