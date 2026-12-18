//! Bounded map-only document envelopes decoded into the actual shared Action.
use super::{Request, Result, Work, request_bytes};
use crate::insights::{
    budget,
    reports::documents::{invalid, records},
};
use mash_protocol::insights::documents::Action;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Document,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    operation: Operation,
    request: Action,
    #[serde(default)]
    question_periods: bool,
}

pub(in crate::insights) fn decode(body: &[u8], work: &Work<'_>) -> Result<Request> {
    work.check()?;
    // Keep the HTTP buffer alive beside decode scratch and all owned defaults.
    let child = super::remaining(work, body.len())?;
    budget::records(body, child.max_bytes).map_err(|refusal| match refusal {
        budget::Refusal::Invalid => invalid("Invalid document request."),
        budget::Refusal::TooLarge => super::topics::Error::Budget.into(),
    })?;
    let raw = serde_json::from_slice(body).map_err(|_| invalid("Invalid document request."))?;
    records::envelope(raw, &child)?;
    let envelope: Envelope =
        serde_json::from_slice(body).map_err(|_| invalid("Invalid document request."))?;
    let Operation::Document = envelope.operation;
    let request = Request {
        request: envelope.request,
        question_periods: envelope.question_periods,
    };
    let held = request_bytes(&request, &child)?;
    super::super::validate(&request.request, &super::remaining(&child, held)?)?;
    work.check()?;
    Ok(request)
}
