//! Preserve the old operation's integer/float identity while decoding once.
use super::budget;
use mash_protocol::analytics::Scalar;
use serde::{
    Deserialize, Deserializer,
    de::{DeserializeSeed, Error, SeqAccess, Visitor},
};
use serde_json::value::RawValue;
use std::fmt;

pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    decoder: D,
) -> Result<Vec<Vec<Scalar>>, D::Error> {
    decoder.deserialize_seq(Rows)
}

struct Rows;
struct Row;
struct Cell;

impl<'de> Visitor<'de> for Rows {
    type Value = Vec<Vec<Scalar>>;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("analytical rows")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
        // The preflight charges Vec doubling plus four initial slots; do not
        // reserve from an untrusted size hint or collect an intermediate table.
        let mut rows = Vec::new();
        while let Some(row) = sequence.next_element_seed(Row)? {
            rows.push(row);
        }
        Ok(rows)
    }
}

impl<'de> DeserializeSeed<'de> for Row {
    type Value = Vec<Scalar>;
    fn deserialize<D: Deserializer<'de>>(self, decoder: D) -> Result<Self::Value, D::Error> {
        decoder.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for Row {
    type Value = Vec<Scalar>;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("one analytical row")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
        let mut row = Vec::new();
        while let Some(value) = sequence.next_element_seed(Cell)? {
            row.push(value);
        }
        Ok(row)
    }
}

impl<'de> DeserializeSeed<'de> for Cell {
    type Value = Scalar;
    fn deserialize<D: Deserializer<'de>>(self, decoder: D) -> Result<Self::Value, D::Error> {
        let raw = <&RawValue>::deserialize(decoder)?;
        if budget::integer_literal(raw.get()) {
            // serde_json ordinarily presents the integer token -0 as f64
            // negative zero. Python presents int0; typed pie categories must
            // not acquire a different identity at this boundary.
            raw.get()
                .parse::<i64>()
                .map(Scalar::Integer)
                .map_err(D::Error::custom)
        } else {
            serde_json::from_str::<Scalar>(raw.get()).map_err(D::Error::custom)
        }
    }
}
