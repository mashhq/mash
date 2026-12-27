//! Runtime bodies describe a selection; their history and memory grant no authority.
pub(super) mod memory;
pub(super) mod selection;
#[cfg(test)]
mod tests;

use super::{
    Error, Result, Work,
    period::{self, Resolved},
    store::{self, Scope},
};
use crate::insights::{
    analysis_input::records,
    budget,
    chart_metadata::objects::Fields,
    dispatch::{self, Code},
    source::Claim,
};
use mash_protocol::{
    analytics::Dataset,
    insights::reflection::{Period, Pushback, Writeup},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::value::RawValue;

pub(super) enum Operation {
    Reflection {
        writeup: Option<Box<Writeup>>,
        fingerprint: Option<String>,
        pushback: Option<Box<Pushback>>,
    },
    Prompts {
        limit: u32,
        scorer: Option<String>,
    },
    Facts {
        fingerprint: String,
    },
}
pub(in crate::insights) struct Input {
    pub(super) operation: Operation,
    pub(super) period: Resolved,
    pub(super) scope: Option<Scope>,
    /// Preserve no machine filter versus an explicitly empty filter.
    pub(super) nodes: Option<Vec<String>>,
    /// Only selectors and a digest survive; execution must verify canonical reads.
    pub(super) claim: Option<Claim>,
}
impl Input {
    /// Retain this admitted input alongside canonical reads and derived output.
    pub(super) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        selection::retained(self, work)
    }
}

fn invalid() -> Error {
    Error::InvalidDataset("invalid reflection request")
}
fn parsed<'a, T: Deserialize<'a>>(raw: &'a RawValue) -> Result<T> {
    serde_json::from_str(raw.get()).map_err(|_| invalid())
}
fn required<T: DeserializeOwned>(fields: &Fields<'_>, name: &str) -> Result<T> {
    parsed(fields.0.get(name).ok_or_else(invalid)?)
}
fn optional<T: DeserializeOwned>(fields: &Fields<'_>, name: &str) -> Result<Option<T>> {
    fields
        .0
        .get(name)
        .map(|raw| parsed(raw))
        .transpose()
        .map(Option::flatten)
}
fn field<'a>(fields: &'a Fields<'a>, name: &str) -> Option<&'a RawValue> {
    fields
        .0
        .get(name)
        .copied()
        .filter(|raw| raw.get() != "null")
}
fn text(value: &str, maximum: usize) -> Result<()> {
    if value.is_empty() || value.chars().take(maximum + 1).count() > maximum {
        Err(invalid())
    } else {
        Ok(())
    }
}
fn store_error(error: &store::Error) -> Error {
    match error {
        store::Error::Work(error) => Error::Work(*error),
        _ => invalid(),
    }
}

pub(in crate::insights) fn decode(
    body: &[u8],
    work: &Work<'_>,
) -> std::result::Result<Option<Input>, Vec<u8>> {
    #[derive(serde::Deserialize)]
    struct Probe<'a> {
        #[serde(borrow)]
        operation: &'a RawValue,
    }
    work.check()
        .map_err(|error| crate::insights::analysis::work_failure(error, Code::Deadline))?;
    let probe =
        serde_json::from_slice::<Probe<'_>>(body).map_err(|_| dispatch::invalid_request())?;
    let tag = dispatch::tag(probe.operation, "reflection_prompts".len())
        .map_err(|()| dispatch::invalid_request())?;
    if !matches!(
        tag.as_ref(),
        "reflection" | "reflection_prompts" | "reflection_facts"
    ) {
        return Ok(None);
    }
    work.check()
        .map_err(|error| crate::insights::analysis::work_failure(error, Code::Deadline))?;
    budget::records(body, work.max_bytes.min(budget::DECODED_BYTES)).map_err(|refusal| {
        match refusal {
            budget::Refusal::Invalid => dispatch::invalid_request(),
            budget::Refusal::TooLarge => dispatch::failure(
                Code::InputTooLarge,
                "Reflection decoded allocation exceeds its bound; use a smaller selection.",
            ),
        }
    })?;
    decoded(body, &tag, work)
        .map(Some)
        .map_err(|error| match error {
            Error::Work(error) => crate::insights::analysis::work_failure(error, Code::Deadline),
            _ => dispatch::invalid_request(),
        })
}

fn decoded(body: &[u8], tag: &str, work: &Work<'_>) -> Result<Input> {
    work.check()?;
    let fields: Fields<'_> = serde_json::from_slice(body).map_err(|_| invalid())?;
    for name in fields.0.keys() {
        work.check()?;
        let accepted = matches!(name.as_str(), "operation" | "scope" | "period" | "nodes")
            || match tag {
                "reflection" => matches!(
                    name.as_str(),
                    "dataset" | "interruptions" | "writeup" | "fingerprint" | "pushback" | "memory"
                ),
                "reflection_prompts" => matches!(name.as_str(), "dataset" | "limit" | "scorer"),
                _ => name == "fingerprint",
            };
        if !accepted {
            return Err(invalid());
        }
    }
    let encoded_period = field(&fields, "period").ok_or_else(invalid)?;
    let _: Fields<'_> = parsed_fields(encoded_period)?;
    let period: Period = parsed(encoded_period)?;
    let period = period::resolve(&period, work)?;
    let mut scope: Option<Scope> = field(&fields, "scope")
        .map(|raw| {
            parsed_fields(raw)?;
            parsed(raw)
        })
        .transpose()?;
    if let Some(scope) = &mut scope {
        scope.canonical(work).map_err(|error| store_error(&error))?;
        if scope.subjects.is_some() || scope.topics.is_some() {
            return Err(invalid());
        }
    }
    let mut nodes: Option<Vec<String>> = optional(&fields, "nodes")?;
    selection::nodes(&mut nodes, scope.as_ref(), work)?;
    let operation = match tag {
        "reflection" => {
            if let Some(raw) = field(&fields, "memory") {
                memory::validate(raw, work)?;
            }
            if let Some(raw) = field(&fields, "interruptions") {
                selection::interruptions(raw, work)?;
            }
            let writeup = field(&fields, "writeup")
                .map(|raw| writeup(raw, work).map(Box::new))
                .transpose()?;
            let pushback = field(&fields, "pushback")
                .map(|raw| pushback(raw, work).map(Box::new))
                .transpose()?;
            let fingerprint: Option<String> = optional(&fields, "fingerprint")?;
            if let Some(value) = &fingerprint {
                text(value, 512)?;
            }
            Operation::Reflection {
                writeup,
                fingerprint,
                pushback,
            }
        }
        "reflection_prompts" => {
            let limit: u32 = required(&fields, "limit")?;
            if !(1..=12_000).contains(&limit) {
                return Err(invalid());
            }
            let scorer: Option<String> = optional(&fields, "scorer")?;
            if let Some(value) = &scorer {
                text(value, 128)?;
            }
            Operation::Prompts { limit, scorer }
        }
        _ => {
            let fingerprint: String = required(&fields, "fingerprint")?;
            text(&fingerprint, 512)?;
            Operation::Facts { fingerprint }
        }
    };
    let claim = if tag == "reflection_facts" {
        None
    } else {
        let raw = field(&fields, "dataset").ok_or_else(invalid)?;
        let mut decoder = serde_json::Deserializer::from_str(raw.get());
        let data: Dataset = records::dataset(&mut decoder).map_err(|_| invalid())?;
        selection::matches(&data, &period, scope.as_ref(), nodes.as_deref(), work)?;
        Some(Claim::new(data, work)?)
    };
    let input = Input {
        operation,
        period,
        scope,
        nodes,
        claim,
    };
    input.retained_bytes(work)?;
    Ok(input)
}

fn parsed_fields(raw: &RawValue) -> Result<Fields<'_>> {
    serde_json::from_str(raw.get()).map_err(|_| invalid())
}

/// Decode the actual shared writeup, restoring only released Python defaults.
pub(super) fn writeup(raw: &RawValue, work: &Work<'_>) -> Result<Writeup> {
    store::decode_writeup(raw, work, store::Mode::Incoming).map_err(|error| store_error(&error))
}
pub(super) fn pushback(raw: &RawValue, work: &Work<'_>) -> Result<Pushback> {
    let fields = parsed_fields(raw)?;
    if let Some(raw) = field(&fields, "scores") {
        for raw in parsed::<Vec<&RawValue>>(raw)? {
            work.check()?;
            let fields = parsed_fields(raw)?;
            parsed_fields(field(&fields, "ref").ok_or_else(invalid)?)?;
        }
    }
    let value: Pushback = parsed(raw)?;
    store::pushback_shape(&value, work).map_err(|error| store_error(&error))?;
    Ok(value)
}
