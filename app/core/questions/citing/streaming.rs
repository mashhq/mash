//! Read complete parts from a JSON prefix using Serde's normal JSON parser.
//! An incomplete part is never shown. Every complete part passes the same
//! citation and number checks as the final draft, before it reaches progress.
use super::{Draft, DraftPart, StepResult, check};
use crate::core::questions::progress::Progress;
use serde::Deserializer;
use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use std::fmt;

const MAX_BYTES: usize = 1024 * 1024;

pub(crate) struct Reading<'a> {
    text: String,
    shown: usize,
    failed: bool,
    question: &'a str,
    steps: &'a [StepResult],
    progress: &'a Progress,
}

impl<'a> Reading<'a> {
    pub(crate) fn new(question: &'a str, steps: &'a [StepResult], progress: &'a Progress) -> Self {
        Self {
            text: String::new(),
            shown: 0,
            failed: false,
            question,
            steps,
            progress,
        }
    }

    pub(crate) fn observe(&mut self, delta: Option<&str>) {
        let Some(delta) = delta else {
            self.text.clear();
            self.shown = 0;
            self.failed = false;
            self.progress.parts(Vec::new());
            return;
        };
        if self.failed {
            return;
        }
        if delta.len() > MAX_BYTES.saturating_sub(self.text.len()) {
            self.reject();
            return;
        }
        self.text.push_str(delta);
        let mut parts = Vec::new();
        let mut decoder = serde_json::Deserializer::from_str(&self.text);
        let parsed = decoder
            .deserialize_map(Prefix(&mut parts))
            .and_then(|()| decoder.end());
        if parsed.is_err_and(|error| !error.is_eof()) {
            self.reject();
            return;
        }
        if parts.len() <= self.shown {
            return;
        }
        let draft = Draft {
            parts,
            unrecorded: Vec::new(),
        };
        match check(draft, self.question, self.steps) {
            Ok((checked, _)) => {
                self.shown = checked.len();
                self.progress.parts(checked);
            }
            Err(_) => self.reject(),
        }
    }

    fn reject(&mut self) {
        self.failed = true;
        self.text.clear();
        self.shown = 0;
        self.progress.parts(Vec::new());
    }
}

/// A strict root object. EOF is allowed only by the caller; all other
/// syntax/schema errors discard the provisional draft until correction.
struct Prefix<'a>(&'a mut Vec<DraftPart>);

impl<'de> Visitor<'de> for Prefix<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an answer with parts and unrecorded")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut parts = false;
        let mut unrecorded = false;
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "parts" if !parts => {
                    parts = true;
                    map.next_value_seed(Parts(self.0))?;
                }
                "unrecorded" if !unrecorded => {
                    unrecorded = true;
                    let points = map.next_value::<Vec<String>>()?;
                    if points.len() > 5 || points.iter().any(|point| point.chars().count() > 300) {
                        return Err(A::Error::custom("unrecorded exceeds its bounds"));
                    }
                }
                _ => return Err(A::Error::custom("unknown or repeated answer field")),
            }
        }
        if parts && unrecorded {
            Ok(())
        } else {
            Err(A::Error::custom("missing answer field"))
        }
    }
}

struct Parts<'a>(&'a mut Vec<DraftPart>);

impl<'de> DeserializeSeed<'de> for Parts<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, decoder: D) -> Result<(), D::Error> {
        decoder.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for Parts<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("up to eight complete answer parts")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<(), A::Error> {
        while let Some(part) = sequence.next_element::<DraftPart>()? {
            if self.0.len() == 8 {
                return Err(A::Error::custom("too many answer parts"));
            }
            self.0.push(part);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
