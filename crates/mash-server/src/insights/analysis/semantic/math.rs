//! Bounded signed numerical leaves; no inference or external model access.
use super::{EmbeddingBatch, Error, Options, Prepared, Result, Work, topics};
use std::io::{self, Write};

struct Count<'a, 'b> {
    bytes: usize,
    work: &'a Work<'b>,
    error: Option<topics::Error>,
}
impl Write for Count<'_, '_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let next = self
            .bytes
            .checked_add(data.len())
            .ok_or(topics::Error::Budget)
            .and_then(|bytes| {
                self.work.allocation(bytes.saturating_mul(8))?;
                Ok(bytes)
            });
        match next {
            Ok(bytes) => {
                self.bytes = bytes;
                Ok(data.len())
            }
            Err(error) => {
                self.error = Some(error);
                Err(io::Error::other("semantic input budget"))
            }
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn admit(
    prepared: &Prepared,
    options: &Options,
    batch: &EmbeddingBatch,
    work: &Work<'_>,
) -> Result<usize> {
    let mut counter = Count {
        bytes: 0,
        work,
        error: None,
    };
    // Only measure actual typed leaves; no second public schema or JSON copy.
    let metadata = (
        &prepared.source_revision,
        &prepared.scope,
        &prepared.sources,
        &prepared.warnings,
        &prepared.units,
        &prepared.coverage,
        &prepared.guidance,
        &prepared.preparation_changes,
        &prepared.acknowledgement_excluded,
        options,
    );
    serde_json::to_writer(&mut counter, &metadata)
        .map_err(|_| Error::Work(counter.error.unwrap_or(topics::Error::Budget)))?;
    let rows = prepared
        .units
        .len()
        .checked_add(prepared.guidance.len())
        .ok_or(topics::Error::Budget)?;
    let elements = work.elements(rows, batch.dimensions)?;
    let batch_bytes = batch_bytes(batch, work)?;
    let baseline = counter
        .bytes
        .checked_mul(8)
        .and_then(|bytes| bytes.checked_add(batch_bytes))
        .and_then(|bytes| bytes.checked_add(elements.checked_mul(32)?))
        .and_then(|bytes| bytes.checked_add(rows.checked_mul(256)?))
        .ok_or(topics::Error::Budget)?;
    work.allocation(baseline)?;
    Ok(baseline)
}

/// Count real owned numeric buffers, not their much longer decimal encoding.
pub(in super::super) fn batch_bytes(
    batch: &EmbeddingBatch,
    work: &Work<'_>,
) -> std::result::Result<usize, topics::Error> {
    let base = batch
        .vectors
        .capacity()
        .checked_mul(size_of::<mash_protocol::insights::analysis::EmbeddingVector>())
        .and_then(|bytes| bytes.checked_add(batch.recipe.capacity()))
        .and_then(|bytes| bytes.checked_add(batch.model.capacity()))
        .and_then(|bytes| bytes.checked_add(batch.device.capacity()))
        .ok_or(topics::Error::Budget)?;
    batch.vectors.iter().try_fold(base, |bytes, vector| {
        work.check()?;
        bytes
            .checked_add(
                vector
                    .values
                    .capacity()
                    .checked_mul(size_of::<f64>())
                    .ok_or(topics::Error::Budget)?,
            )
            .and_then(|bytes| bytes.checked_add(vector.fingerprint.capacity()))
            .ok_or(topics::Error::Budget)
    })
}

pub(super) fn normalize(values: &[f64], output: &mut [f64], work: &Work<'_>) -> Result<()> {
    if values.iter().any(|value| !value.is_finite()) {
        return Err(Error::InvalidEmbeddings("embedding values must be finite"));
    }
    let squares: Vec<_> = values.iter().map(|value| value * value).collect();
    let norm = super::super::terms::sum_values(&squares, work)?.sqrt();
    if norm == 0.0 {
        return Err(Error::InvalidEmbeddings(
            "embedding vectors must be nonzero",
        ));
    }
    // Preserve NumPy's overflow-to-infinity row norm: finite large inputs then
    // normalize to zeros. Installed-model ingress deliberately refuses these.
    for (index, (value, target)) in values.iter().zip(output).enumerate() {
        if index % 1024 == 0 {
            work.check()?;
        }
        *target = value / norm;
    }
    Ok(())
}

pub(super) fn dot(left: &[f64], right: &[f64], work: &Work<'_>) -> Result<f64> {
    if left.len() != right.len() {
        return Err(Error::InvalidEmbeddings(
            "semantic vector dimensions differ",
        ));
    }
    let mut total = 0.0;
    for (index, (left, right)) in left.iter().zip(right).enumerate() {
        if index % 1024 == 0 {
            work.check()?;
        }
        if !left.is_finite() || !right.is_finite() {
            return Err(Error::InvalidEmbeddings("semantic values must be finite"));
        }
        total += left * right;
    }
    Ok(total)
}

pub(super) fn centroid(rows: &[&[f64]], output: &mut [f64], work: &Work<'_>) -> Result<()> {
    if rows.is_empty() || rows.iter().any(|row| row.len() != output.len()) {
        return Err(Error::MissingGuidance);
    }
    for (column, target) in output.iter_mut().enumerate() {
        work.check()?;
        let sum = if rows[0].len() == 1 {
            super::super::terms::sum_values(
                &rows.iter().map(|row| row[column]).collect::<Vec<_>>(),
                work,
            )?
        } else {
            rows.iter().fold(0.0, |sum, row| sum + row[column])
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "category description/example count is bounded by validated controls"
        )]
        {
            *target = sum / rows.len() as f64;
        }
    }
    let norm = dot(output, output, work)?.sqrt();
    if norm <= f64::EPSILON {
        return Err(Error::InvalidCategory);
    }
    for value in output {
        *value /= norm;
    }
    Ok(())
}
