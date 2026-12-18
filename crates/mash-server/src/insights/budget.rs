//! Conservative decoded allocation admission, before constructing a result table.
use mash_protocol::analytics::Scalar;
use serde::Deserialize;
use serde::de::{DeserializeSeed, Error, SeqAccess, Visitor};
use serde_json::value::RawValue;
use std::{fmt, mem::size_of};

pub(super) const DECODED_BYTES: usize = 512 * 1024 * 1024;

#[derive(Deserialize)]
struct Request<'a> {
    #[serde(borrow)]
    result: ResultRows<'a>,
}

#[derive(Deserialize)]
struct ResultRows<'a> {
    #[serde(borrow)]
    rows: &'a RawValue,
}

pub(super) enum Refusal {
    Invalid,
    TooLarge,
}

struct Budget {
    remaining: usize,
    exhausted: bool,
}

impl Budget {
    fn charge(&mut self, bytes: usize) -> Result<(), ()> {
        if let Some(left) = self.remaining.checked_sub(bytes) {
            self.remaining = left;
            Ok(())
        } else {
            self.exhausted = true;
            Err(())
        }
    }
}

struct Rows<'a>(&'a mut Budget);
struct Row<'a>(&'a mut Budget);

impl<'de> DeserializeSeed<'de> for Rows<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for Rows<'_> {
    type Value = ();
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("analytical rows")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<(), A::Error> {
        // Vec doubles its capacity; four initial slots also cover short Vecs.
        self.0
            .charge(4 * size_of::<Vec<Scalar>>())
            .map_err(|()| A::Error::custom("decoded allocation budget"))?;
        while sequence.next_element_seed(Row(&mut *self.0))?.is_some() {}
        Ok(())
    }
}

impl<'de> DeserializeSeed<'de> for Row<'_> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for Row<'_> {
    type Value = ();
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("one analytical row")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<(), A::Error> {
        self.0
            .charge(2 * size_of::<Vec<Scalar>>() + 4 * size_of::<Scalar>())
            .map_err(|()| A::Error::custom("decoded allocation budget"))?;
        while let Some(cell) = sequence.next_element::<&RawValue>()? {
            self.0
                .charge(2 * size_of::<Scalar>())
                .map_err(|()| A::Error::custom("decoded allocation budget"))?;
            let raw = cell.get().as_bytes();
            if raw.first() == Some(&b'"') {
                // Raw JSON bytes upper-bound decoded UTF-8. Four lengths
                // cover the stored string, untagged Scalar's transient copy,
                // and the decoder's geometrically grown escape scratch.
                let bytes = raw
                    .len()
                    .checked_mul(4)
                    .ok_or_else(|| A::Error::custom("decoded allocation budget"))?;
                self.0
                    .charge(bytes)
                    .map_err(|()| A::Error::custom("decoded allocation budget"))?;
            } else if matches!(raw.first(), Some(b'[' | b'{')) {
                return Err(A::Error::custom("analytical cells must be scalars"));
            } else if !integer(cell.get()) {
                return Err(A::Error::custom(
                    "integer cell exceeds signed 64-bit bounds",
                ));
            }
        }
        Ok(())
    }
}

/// Prevent the shared untagged Scalar decoder rounding an out-of-range integer.
pub(super) fn integer(raw: &str) -> bool {
    if integer_literal(raw) {
        raw.parse::<i64>().is_ok()
    } else {
        true
    }
}

pub(super) fn integer_literal(raw: &str) -> bool {
    matches!(raw.as_bytes().first(), Some(b'-' | b'0'..=b'9'))
        && !raw.bytes().any(|byte| matches!(byte, b'.' | b'e' | b'E'))
}

// Metadata is not a second Value tree. Every lexical value/container/key gets
// 256 bytes for structs, BTreeMap nodes and Vec growth, plus eight raw string
// lengths for nested provenance/Scalar untagged copies and decode scratch.
// This deliberately overcounts punctuation and omitted defaults.
fn metadata(budget: &mut Budget, bytes: &[u8]) -> Result<(), ()> {
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                let start = index;
                index += 1;
                while index < bytes.len() {
                    match bytes[index] {
                        b'\\' => index += 2,
                        b'"' => {
                            index += 1;
                            break;
                        }
                        _ => index += 1,
                    }
                }
                let storage = (index - start).checked_mul(8).ok_or(())?;
                budget.charge(storage.checked_add(256).ok_or(())?)?;
            }
            b'{' | b'[' | b',' | b':' => {
                budget.charge(256)?;
                index += 1;
            }
            _ => index += 1,
        }
    }
    Ok(())
}

pub(super) fn check(body: &[u8], maximum: usize) -> Result<(), Refusal> {
    let request: Request<'_> = serde_json::from_slice(body).map_err(|_| Refusal::Invalid)?;
    let rows = request.result.rows.get();
    let offset = rows.as_ptr().addr() - body.as_ptr().addr();
    let mut budget = Budget {
        remaining: maximum,
        exhausted: false,
    };
    metadata(&mut budget, &body[..offset]).map_err(|()| Refusal::TooLarge)?;
    metadata(&mut budget, &body[offset + rows.len()..]).map_err(|()| Refusal::TooLarge)?;
    let mut decoder = serde_json::Deserializer::from_str(rows);
    Rows(&mut budget).deserialize(&mut decoder).map_err(|_| {
        if budget.exhausted {
            Refusal::TooLarge
        } else {
            Refusal::Invalid
        }
    })
}

/// A record-shaped numerical request uses the same conservative accounting as
/// chart metadata. This is allocation admission, not schema validation; no
/// second owned JSON tree or chart row assumptions are involved.
pub(super) fn records(body: &[u8], maximum: usize) -> Result<(), Refusal> {
    let _: &RawValue = serde_json::from_slice(body).map_err(|_| Refusal::Invalid)?;
    let mut budget = Budget {
        remaining: maximum,
        exhausted: false,
    };
    metadata(&mut budget, body).map_err(|()| Refusal::TooLarge)
}

#[cfg(test)]
mod tests;
