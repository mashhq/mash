//! Only wording crosses the saved-question runtime boundary.
use super::{Error, dispatch};
use crate::insights::{
    analysis::{self, topics::Work},
    budget,
    reports::questions,
};
use mash_protocol::{
    insights::questions::{Action, Questions},
    shared::client::analytics::RUNTIME_RESPONSE_BYTES,
};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::path::Path;

#[derive(Deserialize)]
enum Operation {
    #[serde(rename = "saved_questions")]
    SavedQuestions,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<'a> {
    operation: Operation,
    #[serde(borrow)]
    request: &'a RawValue,
}

#[derive(serde::Serialize)]
struct Success<'a> {
    ok: bool,
    result: &'a Questions,
}

pub(in crate::insights) fn decode(body: &[u8], work: &Work<'_>) -> Result<Action, Vec<u8>> {
    work.check()
        .map_err(|error| analysis::work_failure(error, dispatch::Code::Deadline))?;
    budget::records(body, work.max_bytes.saturating_sub(body.len())).map_err(|refusal| {
        match refusal {
            budget::Refusal::Invalid => dispatch::invalid_request(),
            budget::Refusal::TooLarge => dispatch::failure(
                dispatch::Code::InputTooLarge,
                "Saved question decoded allocation exceeds its bound.",
            ),
        }
    })?;
    let envelope: Envelope<'_> =
        serde_json::from_slice(body).map_err(|_| dispatch::invalid_request())?;
    let Operation::SavedQuestions = envelope.operation;
    let child = Work {
        max_bytes: work.max_bytes.saturating_sub(body.len()),
        ..*work
    };
    questions::decode_action(envelope.request, &child).map_err(|error| match error {
        Error::Work(error) => analysis::work_failure(error, dispatch::Code::Deadline),
        _ => dispatch::invalid_request(),
    })
}

pub(super) fn execute(input: Action, root: &Path, work: &Work<'_>) -> Result<Vec<u8>, Error> {
    let held = questions::request_bytes(&input, work)?;
    let child = Work {
        max_bytes: work
            .max_bytes
            .checked_sub(held)
            .ok_or(analysis::topics::Error::Budget)?,
        ..*work
    };
    let store = questions::Store::open(root, &child)?;
    let response = Questions {
        questions: match &input {
            Action::List => store.list(&child)?,
            Action::Save { question } => vec![store.save(question, &child)?],
            Action::Delete { id } => {
                store.delete(id, &child)?;
                Vec::new()
            }
        },
    };
    child.allocation(
        store
            .retained_bytes(&child)?
            .saturating_add(questions::response_bytes(&response, &child)?),
    )?;
    drop(store);
    drop(input);
    super::super::files::encode(
        &Success {
            ok: true,
            result: &response,
        },
        questions::response_bytes(&response, work)?,
        RUNTIME_RESPONSE_BYTES,
        work,
    )
}

pub(super) fn error(error: &Error) -> Vec<u8> {
    match error {
        Error::Conflict => dispatch::failure(
            dispatch::Code::QuestionConflict,
            "This question already exists. Reload your saved questions.",
        ),
        error => super::error(error),
    }
}
