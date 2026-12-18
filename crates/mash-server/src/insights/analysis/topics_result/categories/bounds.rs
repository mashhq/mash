//! Retained parent buffers remain charged while per-category vocabulary is live.
use super::{EmbeddingBatch, Error, Options, Prepared, Result, Run, Work, metadata, semantic};

pub(super) fn admit(
    prepared: &Prepared,
    options: &Options,
    batch: &EmbeddingBatch,
    run: &Run,
    work: &Work<'_>,
) -> Result<usize> {
    let mut bytes = metadata::admit(prepared, options, run, work)?;
    bytes = bytes
        .checked_add(semantic::batch_bytes(batch, work)?)
        .ok_or(Error::Budget)?;
    for unit in &prepared.units {
        work.check()?;
        // Retained source text and the selected contents vector may coexist.
        bytes = unit
            .content
            .capacity()
            .checked_mul(2)
            .and_then(|text| bytes.checked_add(text))
            .ok_or(Error::Budget)?;
    }
    // Scores and every retained topic_weights column coexist during assembly.
    bytes = prepared
        .units
        .len()
        .checked_mul(options.controls.categories.len())
        .and_then(|elements| elements.checked_mul(16))
        .and_then(|matrix| bytes.checked_add(matrix))
        .ok_or(Error::Budget)?;
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(super) fn remaining<'a>(baseline: usize, work: &'a Work<'a>) -> Result<Work<'a>> {
    Ok(Work {
        deadline: work.deadline,
        cancelled: work.cancelled,
        max_bytes: work.max_bytes.checked_sub(baseline).ok_or(Error::Budget)?,
    })
}
