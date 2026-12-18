//! Definition operations on an already authenticated group root, without history reads.
mod capacity;
mod input;
#[cfg(test)]
mod tests;

use super::{Result, Store, Work, prepare, require_question_periods, topics};
use mash_protocol::insights::documents::{Action, Documents};
use std::path::Path;

pub(in crate::insights) use capacity::{request_bytes, response_bytes};
pub(in crate::insights) use input::decode;

/// Only the actual shared action is owned; no second definition schema.
#[derive(Debug)]
pub(in crate::insights) struct Request {
    pub(in crate::insights) request: Action,
    pub(in crate::insights) question_periods: bool,
}

fn remaining<'a>(work: &Work<'a>, held: usize) -> Result<Work<'a>> {
    work.allocation(held)?;
    Ok(Work {
        max_bytes: work
            .max_bytes
            .checked_sub(held)
            .ok_or(topics::Error::Budget)?,
        ..*work
    })
}

/// The caller checks root configuration/authorization and retains CPU admission.
/// A configured Month is pure and must not open or create the documents store.
pub(in crate::insights) fn execute(
    request: Request,
    root: &Path,
    now: jiff::Timestamp,
    work: &Work<'_>,
) -> Result<Documents> {
    let held = request_bytes(&request, work)?.saturating_add(root.as_os_str().len());
    let child = remaining(work, held)?;
    super::validate(&request.request, &child)?;
    let response = match &request.request {
        Action::Month { preset } => Documents {
            reports: Vec::new(),
            prepared: Some(super::month(preset, now, &child)?),
        },
        action => stored(action, request.question_periods, root, now, &child)?,
    };
    for report in &response.reports {
        child.check()?;
        require_question_periods(&report.definition, request.question_periods)?;
    }
    if let Some(prepared) = &response.prepared {
        require_question_periods(&prepared.report.definition, request.question_periods)?;
    }
    // The original request remains alive beside every returned capacity here.
    child.allocation(response_bytes(&response, &child)?)?;
    drop(request);
    Ok(response)
}

fn stored(
    action: &Action,
    accepted: bool,
    root: &Path,
    now: jiff::Timestamp,
    work: &Work<'_>,
) -> Result<Documents> {
    let store = Store::open(root, work)?;
    let mut response = Documents {
        reports: Vec::new(),
        prepared: None,
    };
    let report = match action {
        Action::List => {
            response.reports = store.list(work)?;
            return Ok(response);
        }
        Action::Get { id } => store.get(id, None, work)?,
        Action::Prepare {
            id,
            expected_revision,
        } => {
            let report = store.get(id, Some(*expected_revision), work)?;
            // Release Store's directory allocation before calendar preparation.
            drop(store);
            response.prepared = Some(prepare(report, now, work)?);
            return Ok(response);
        }
        Action::Save {
            definition,
            id,
            expected_revision,
        } => store.save(
            definition,
            id.as_deref(),
            *expected_revision,
            accepted,
            work,
        )?,
        Action::Delete {
            id,
            expected_revision,
        } => {
            store.delete(id, *expected_revision, work)?;
            return Ok(response);
        }
        Action::Duplicate {
            id,
            expected_revision,
            name,
        } => {
            let previous = store.get(id, Some(*expected_revision), work)?;
            require_question_periods(&previous.definition, accepted)?;
            drop(previous);
            store.duplicate(id, *expected_revision, name, work)?
        }
        Action::Month { .. } => return Err(super::invalid("Month must not open storage.")),
    };
    // The Store and its scratch allowance coexist with the response Vec slot.
    work.allocation(
        store
            .retained_bytes(work)?
            .saturating_add(super::retained_bytes(&report, work)?)
            .saturating_add(size_of::<mash_protocol::insights::documents::SavedDocument>()),
    )?;
    response
        .reports
        .try_reserve_exact(1)
        .map_err(|_| topics::Error::Budget)?;
    response.reports.push(report);
    work.allocation(
        store
            .retained_bytes(work)?
            .saturating_add(response_bytes(&response, work)?),
    )?;
    Ok(response)
}

/// Encode the complete runtime success envelope beside the actual typed response.
/// execute consumes/drops its request and Store before this phase; a caller
/// retaining other buffers must pass their remaining Work allowance.
pub(in crate::insights) fn encode(response: &Documents, work: &Work<'_>) -> Result<Vec<u8>> {
    #[derive(serde::Serialize)]
    struct Success<'a> {
        ok: bool,
        result: &'a Documents,
    }
    Ok(super::super::files::encode(
        &Success {
            ok: true,
            result: response,
        },
        response_bytes(response, work)?,
        mash_protocol::shared::client::analytics::RUNTIME_RESPONSE_BYTES,
        work,
    )?)
}
