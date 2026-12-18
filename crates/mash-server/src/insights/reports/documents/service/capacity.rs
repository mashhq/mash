//! Concrete owned capacities, including spare report vector slots and pinned charts.
use super::{Request, Result, Work};
use mash_protocol::insights::documents::{Action, Documents, SavedDocument};

pub(in crate::insights) fn request_bytes(value: &Request, work: &Work<'_>) -> Result<usize> {
    let mut bytes = size_of::<Request>();
    match &value.request {
        Action::List => {}
        Action::Get { id } | Action::Prepare { id, .. } | Action::Delete { id, .. } => {
            bytes = bytes.saturating_add(id.capacity());
        }
        Action::Duplicate { id, name, .. } => {
            bytes = bytes
                .saturating_add(id.capacity())
                .saturating_add(name.capacity());
        }
        Action::Save { definition, id, .. } => {
            bytes = bytes.saturating_add(super::super::definition_bytes(definition, work)?);
            if let Some(id) = id {
                bytes = bytes.saturating_add(id.capacity());
            }
        }
        Action::Month { preset } => {
            bytes = bytes
                .saturating_add(preset.month.capacity())
                .saturating_add(preset.time_zone.capacity());
        }
    }
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(in crate::insights) fn response_bytes(value: &Documents, work: &Work<'_>) -> Result<usize> {
    let mut bytes = size_of::<Documents>().saturating_add(
        value
            .reports
            .capacity()
            .saturating_mul(size_of::<SavedDocument>()),
    );
    for report in &value.reports {
        work.check()?;
        bytes = bytes.saturating_add(
            super::super::retained_bytes(report, work)?.saturating_sub(size_of::<SavedDocument>()),
        );
        work.allocation(bytes)?;
    }
    if let Some(prepared) = &value.prepared {
        bytes = bytes.saturating_add(
            super::super::prepared_bytes(prepared, work)?.saturating_sub(size_of_val(prepared)),
        );
    }
    work.allocation(bytes)?;
    Ok(bytes)
}
