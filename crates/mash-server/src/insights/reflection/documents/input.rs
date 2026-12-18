//! Document inputs either claim existing evidence or ask for canonical evidence.
use super::super::{
    Work,
    context_size::Size,
    input, period,
    sections::{lookup, service, storage},
};
use crate::insights::{
    analysis,
    analysis_input::records,
    budget,
    chart_metadata::objects::Fields,
    dispatch::{self, Code},
    reports::documents,
    source::Claim,
};
use mash_protocol::{analytics::Dataset, insights::documents::Definition};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::value::RawValue;
#[cfg(test)]
mod tests;

pub(super) enum Operation {
    Read,
    Section(Box<service::Section>),
    Lookup(lookup::Request),
}

pub(in crate::insights) struct Input {
    pub(super) definition: Definition,
    pub(super) period: period::Resolved,
    pub(super) claim: Option<Claim>,
    pub(super) operation: Operation,
}

type Result<T> = std::result::Result<T, Vec<u8>>;

fn invalid() -> Vec<u8> {
    dispatch::invalid_request()
}
fn work_error(error: analysis::topics::Error) -> Vec<u8> {
    analysis::work_failure(error, Code::Deadline)
}
fn history_error(error: &super::super::Error) -> Vec<u8> {
    match error {
        super::super::Error::Work(error) => work_error(*error),
        _ => invalid(),
    }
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

pub(in crate::insights) fn decode(body: &[u8], work: &Work<'_>) -> Result<Input> {
    work.check().map_err(work_error)?;
    let child = Work {
        max_bytes: work
            .max_bytes
            .checked_sub(body.len())
            .ok_or_else(|| work_error(analysis::topics::Error::Budget))?,
        ..*work
    };
    budget::records(body, child.max_bytes).map_err(|refusal| match refusal {
        budget::Refusal::Invalid => invalid(),
        budget::Refusal::TooLarge => dispatch::failure(
            Code::InputTooLarge,
            "Document decoded allocation exceeds its bound; use a smaller selection.",
        ),
    })?;
    let fields: Fields<'_> = serde_json::from_slice(body).map_err(|_| invalid())?;
    let tag: String = required(&fields, "operation")?;
    if !matches!(
        tag.as_str(),
        "document_read" | "document_section" | "document_lookup"
    ) {
        return Err(invalid());
    }
    for name in fields.0.keys() {
        child.check().map_err(work_error)?;
        if !(matches!(
            name.as_str(),
            "operation" | "definition" | "period" | "dataset" | "memory" | "interruptions"
        ) || (tag == "document_section"
            && matches!(
                name.as_str(),
                "kind"
                    | "draft"
                    | "model"
                    | "expected_history_fingerprint"
                    | "expected_source_revision"
                    | "expected_memory_fingerprint"
            ))
            || (tag == "document_lookup"
                && matches!(
                    name.as_str(),
                    "lookup" | "expected_history_fingerprint" | "expected_source_revision"
                )))
        {
            return Err(invalid());
        }
    }
    let definition =
        documents::decode_definition(field(&fields, "definition").ok_or_else(invalid)?, &child)
            .map_err(|error| crate::insights::reports::runtime::document_input_error(&error))?;
    let raw = field(&fields, "period").ok_or_else(invalid)?;
    let _: Fields<'_> = parsed(raw)?;
    let resolved = period::resolve(&parsed(raw)?, &child).map_err(|error| history_error(&error))?;
    let operation = if tag == "document_read" {
        Operation::Read
    } else if tag == "document_section" {
        Operation::Section(Box::new(section(&fields, &child)?))
    } else {
        // Require an object rather than serde's positional struct representation.
        let _: Fields<'_> = parsed(field(&fields, "lookup").ok_or_else(invalid)?)?;
        Operation::Lookup(lookup::Request {
            lookup: required(&fields, "lookup")?,
            expected_source_revision: required(&fields, "expected_source_revision")?,
            expected_history_fingerprint: required(&fields, "expected_history_fingerprint")?,
        })
    };
    let claim = if fields.0.contains_key("dataset") {
        if let Some(raw) = field(&fields, "memory") {
            input::memory::validate(raw, &child).map_err(|error| history_error(&error))?;
        }
        if let Some(raw) = field(&fields, "interruptions") {
            input::selection::interruptions(raw, &child).map_err(|error| history_error(&error))?;
        }
        Some(claim(&fields, &definition, &resolved, &child)?)
    } else {
        // Clients may omit the dataset for reads. The legacy HTTP write must
        // still prove its selection until the service owns the model call.
        if matches!(&operation, Operation::Section(section) if section.draft.is_some())
            || field(&fields, "memory").is_some()
            || field(&fields, "interruptions").is_some()
        {
            return Err(invalid());
        }
        None
    };
    let mut input = Input {
        definition,
        period: resolved,
        claim,
        operation,
    };
    input.retained_bytes(&child)?;
    Ok(input)
}

fn claim(
    fields: &Fields<'_>,
    definition: &Definition,
    period: &period::Resolved,
    work: &Work<'_>,
) -> Result<Claim> {
    let raw = field(fields, "dataset").ok_or_else(invalid)?;
    let mut decoder = serde_json::Deserializer::from_str(raw.get());
    let data: Dataset = records::dataset(&mut decoder).map_err(|_| invalid())?;
    let scope = service::scope(definition, work).map_err(|error| super::state::failure(&error))?;
    input::selection::matches(
        &data,
        period,
        Some(&scope),
        definition.scope.nodes.as_deref(),
        work,
    )
    .map_err(|error| history_error(&error))?;
    Claim::new(data, work).map_err(work_error)
}

fn section(fields: &Fields<'_>, work: &Work<'_>) -> Result<service::Section> {
    let draft = field(fields, "draft")
        .map(|raw| storage::incoming_draft(raw, work))
        .transpose()
        .map_err(|error| match error {
            storage::StorageError::Work(error) => work_error(error),
            _ => invalid(),
        })?;
    let section = service::Section {
        kind: required(fields, "kind")?,
        draft,
        model: optional(fields, "model")?,
        expected_history_fingerprint: optional(fields, "expected_history_fingerprint")?,
        expected_source_revision: optional(fields, "expected_source_revision")?,
        expected_memory_fingerprint: optional(fields, "expected_memory_fingerprint")?,
    };
    service::validate_request(&section).map_err(|_| invalid())?;
    Ok(section)
}

impl Input {
    pub(super) fn retained_bytes(&mut self, work: &Work<'_>) -> Result<usize> {
        let mut size = Size::new(size_of::<Self>(), work).map_err(|error| history_error(&error))?;
        size.add(
            documents::definition_bytes(&self.definition, work)
                .map_err(|error| crate::insights::reports::runtime::document_input_error(&error))?
                .saturating_sub(size_of::<Definition>()),
        )
        .map_err(|error| history_error(&error))?;
        for text in [
            &self.period.original.start,
            &self.period.original.end,
            &self.period.original.time_zone,
        ] {
            size.string(text).map_err(|error| history_error(&error))?;
        }
        for text in &self.period.identity {
            size.string(text).map_err(|error| history_error(&error))?;
        }
        if let Some(claim) = &self.claim {
            size.add(
                claim
                    .retained_bytes(work)
                    .map_err(work_error)?
                    .saturating_sub(size_of::<Claim>()),
            )
            .map_err(|error| history_error(&error))?;
        }
        if let Operation::Section(section) = &mut self.operation {
            size.add(
                service::request_bytes(section, work)
                    .map_err(|error| super::state::failure(&error))?,
            )
            .map_err(|error| history_error(&error))?;
        }
        if let Operation::Lookup(request) = &self.operation {
            size.add(
                lookup::request_bytes(request, work)
                    .map_err(|error| super::state::lookup_failure(&error))?
                    .saturating_sub(size_of::<lookup::Request>()),
            )
            .map_err(|error| history_error(&error))?;
        }
        Ok(size.bytes)
    }
}
