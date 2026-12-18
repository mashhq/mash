//! Concrete score envelopes and borrowed inputs admitted before storage scratch.
use super::{Error, Pushback, Resolved, SavedScores, Store, Work, friction, store};
use crate::insights::reflection::context_size::Size;

pub(super) fn add(a: usize, b: usize) -> store::Result<usize> {
    a.checked_add(b)
        .ok_or_else(|| super::super::super::topics::Error::Budget.into())
}
pub(super) fn remaining<'a>(work: &Work<'a>, bytes: usize) -> store::Result<Work<'a>> {
    work.allocation(bytes)?;
    Ok(Work {
        max_bytes: work.max_bytes - bytes,
        deadline: work.deadline,
        cancelled: work.cancelled,
    })
}
pub(super) fn storage(
    store: Option<&Store>,
    nodes: Option<&Vec<String>>,
    saved_at: &String,
    work: &Work<'_>,
) -> store::Result<usize> {
    let mut size = Size::new(size_of::<String>(), work)?;
    size.string(saved_at)?;
    if let Some(nodes) = nodes {
        size.add(size_of::<Vec<String>>())?;
        size.strings(nodes)?;
    }
    if let Some(store) = store {
        size.add(store.retained_bytes(work)?)?;
    }
    Ok(size.bytes)
}
pub(super) fn base(
    store: Option<&Store>,
    nodes: Option<&Vec<String>>,
    period: &Resolved,
    saved_at: &String,
    work: &Work<'_>,
) -> store::Result<usize> {
    let mut size = Size::new(storage(store, nodes, saved_at, work)?, work)?;
    // Same bounded bundled-zone workspace used by actual period resolution.
    size.add(size_of::<Resolved>() + 512 * 1024)?;
    for text in [
        &period.original.start,
        &period.original.end,
        &period.original.time_zone,
    ] {
        size.string(text)?;
    }
    for text in &period.identity {
        size.string(text)?;
    }
    Ok(size.bytes)
}
pub(super) fn envelope(
    nodes: Option<&Vec<String>>,
    period: &Resolved,
    pushback: &Pushback,
    saved_at: &String,
    work: &Work<'_>,
) -> store::Result<usize> {
    let mut size = Size::new(size_of::<SavedScores>(), work)?;
    size.add(friction::input_bytes(pushback, work)? - size_of::<Pushback>())?;
    size.string(saved_at)?;
    for text in [
        &period.original.start,
        &period.original.end,
        &period.original.time_zone,
    ] {
        size.string(text)?;
    }
    if let Some(nodes) = nodes {
        size.strings(nodes)?;
    }
    Ok(size.bytes)
}
pub(super) fn invalid_tokens() -> Error {
    Error::InvalidReflection("The joined input-token total exceeds the supported count.")
}
