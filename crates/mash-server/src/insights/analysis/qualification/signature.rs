//! Released content-bound theme identities, independent of evidence order.
use super::{Error, UnitRef, Work};
use sha2::{Digest, Sha256};
use std::fmt::Write;

pub(in super::super) fn signature<'a>(
    algorithm: &str,
    references: impl ExactSizeIterator<Item = &'a UnitRef> + Clone,
    weights: &[f64],
    work: &Work<'_>,
) -> Result<String, Error> {
    work.check()?;
    if references.len() != weights.len() || weights.iter().any(|weight| !weight.is_finite()) {
        return Err(Error::Invalid("invalid topic signature inputs"));
    }
    // Escaping can expand each input byte sixfold. Include owned encoded keys,
    // sort scratch and each entry before constructing the sorted projection.
    let mut bytes = algorithm
        .len()
        .checked_mul(6)
        .and_then(|bytes| bytes.checked_add(1024))
        .ok_or(Error::Budget)?;
    for (index, reference) in references.clone().enumerate() {
        if index % 256 == 0 {
            work.check()?;
        }
        let length = reference
            .source_id
            .len()
            .checked_add(reference.chat_id.len())
            .and_then(|length| {
                length.checked_add(reference.turn_id.as_ref().map_or(0, String::len))
            })
            .and_then(|length| length.checked_mul(6))
            .and_then(|length| length.checked_add(512))
            .ok_or(Error::Budget)?;
        bytes = bytes.checked_add(length).ok_or(Error::Budget)?;
    }
    work.allocation(bytes)?;
    let mut members = Vec::new();
    members
        .try_reserve_exact(weights.len())
        .map_err(|_| Error::Budget)?;
    for (index, (reference, weight)) in references.zip(weights).enumerate() {
        if index % 256 == 0 {
            work.check()?;
        }
        let key = serde_json::to_vec(reference)
            .map_err(|_| Error::Invalid("could not encode topic reference"))?;
        // Fixed decimal formatting rounds the actual binary float to ten
        // places, ties to even, without first multiplying by an inexact 1e10.
        // Parsing back retains the historical float JSON, including -0.0.
        let rounded = format!("{weight:.10}")
            .parse::<f64>()
            .map_err(|_| Error::Invalid("could not round topic weight"))?;
        members.push((key, rounded));
    }
    members.sort_by(|left, right| left.0.cmp(&right.0));
    work.check()?;
    let mut hash = Sha256::new();
    hash.update(b"[");
    hash.update(
        serde_json::to_vec(algorithm)
            .map_err(|_| Error::Invalid("could not encode topic algorithm"))?,
    );
    hash.update(b",[");
    for (index, (reference, weight)) in members.iter().enumerate() {
        if index % 256 == 0 {
            work.check()?;
        }
        if index != 0 {
            hash.update(b",");
        }
        hash.update(b"[");
        hash.update(reference);
        hash.update(b",");
        hash.update(
            serde_json::to_vec(weight)
                .map_err(|_| Error::Invalid("could not encode topic weight"))?,
        );
        hash.update(b"]");
    }
    hash.update(b"]]");
    work.check()?;
    let mut digest = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(digest, "{byte:02x}")
            .map_err(|_| Error::Invalid("could not encode topic signature"))?;
    }
    Ok(digest)
}
