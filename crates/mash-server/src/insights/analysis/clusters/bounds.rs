//! Borrowed Batch, source text/metadata and numerical/output buffers coexist.
use super::{Error, Options, Prepared, Result, Run, Work, metadata, semantic};
use crate::insights::analysis::topics::matrix::Dense;
use mash_protocol::insights::analysis::EmbeddingBatch;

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
    let batch_metadata = batch
        .recipe
        .capacity()
        .checked_add(batch.model.capacity())
        .and_then(|bytes| bytes.checked_add(batch.device.capacity()))
        .ok_or(Error::Budget)?;
    bytes = bytes
        .checked_add(batch_metadata.checked_mul(2).ok_or(Error::Budget)?)
        .ok_or(Error::Budget)?;
    for unit in &prepared.units {
        work.check()?;
        // Original text plus the actual grouped TF-IDF input with newlines.
        bytes = unit
            .content
            .capacity()
            .checked_mul(2)
            .and_then(|text| bytes.checked_add(text))
            .and_then(|bytes| bytes.checked_add(1024))
            .ok_or(Error::Budget)?;
    }
    // Bounded groups/terms/representatives and their retained display strings.
    bytes = bytes.checked_add(256 * 1024).ok_or(Error::Budget)?;
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(super) fn numeric(
    baseline: usize,
    vectors: &Dense,
    labels: usize,
    work: &Work<'_>,
) -> Result<usize> {
    // The numerical kernel counts its own borrowed input capacity. Charge it
    // here once, then give projection a reduced allowance for everything else.
    let retained = baseline
        .checked_add(
            labels
                .checked_mul(size_of::<Option<usize>>())
                .ok_or(Error::Budget)?,
        )
        .and_then(|bytes| bytes.checked_add(vectors.values.capacity().checked_mul(8)?))
        .ok_or(Error::Budget)?;
    work.allocation(retained)?;
    Ok(retained)
}

pub(super) fn remaining<'a>(baseline: usize, work: &'a Work<'a>) -> Result<Work<'a>> {
    Ok(Work {
        deadline: work.deadline,
        cancelled: work.cancelled,
        max_bytes: work.max_bytes.checked_sub(baseline).ok_or(Error::Budget)?,
    })
}
