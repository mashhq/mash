//! Centered, unwhitened PCA coordinates; clustering identity is independent.
//! The finite-iteration SVD kernel itself cannot poll request cancellation.
use super::topics::{Error, Result, Work, matrix::Dense};
use mash_protocol::insights::analysis::{Projection, ProjectionMethod, ProjectionReason};
use nalgebra::{DMatrix, linalg::SVD};

/// A truthful engine recipe for the eventual caller's existing provenance.
pub(super) const RECIPE: &str = "rust-pca-centered-full-svd-nalgebra0.35-v1;v-sign-first-maxabs;unwhitened;padded2;eps=5epsilon;max_niter=10000";

/// Admit simultaneously live input, output, centered data and backend storage.
/// Safe nalgebra APIs allocate internally; this deliberately overcounts copies.
fn footprint(rows: usize, columns: usize, capacity: usize) -> Result<usize> {
    let rank = rows.min(columns);
    let cells = rows.checked_mul(columns).ok_or(Error::Budget)?;
    let factors = rows
        .checked_add(columns)
        .and_then(|n| n.checked_mul(rank))
        .ok_or(Error::Budget)?;
    let vectors = rows
        .checked_add(columns)
        .and_then(|n| n.checked_add(rank))
        .ok_or(Error::Budget)?;
    capacity
        .checked_add(cells.checked_mul(4).ok_or(Error::Budget)?)
        .and_then(|n| n.checked_add(factors.checked_mul(2)?))
        .and_then(|n| n.checked_add(vectors.checked_mul(8)?))
        .and_then(|n| n.checked_add(rows.checked_mul(2)?))
        .and_then(|n| n.checked_add(columns))
        .and_then(|n| n.checked_mul(size_of::<f64>()))
        .ok_or(Error::Budget)
}

fn varied(input: &Dense, work: &Work<'_>) -> Result<bool> {
    for column in 0..input.columns {
        work.check()?;
        let mut minimum = f64::INFINITY;
        let mut maximum = f64::NEG_INFINITY;
        for row in 0..input.rows {
            if row % 1024 == 0 {
                work.check()?;
            }
            let value = input.row(row)[column];
            minimum = minimum.min(value);
            maximum = maximum.max(value);
        }
        // For finite inputs this is exactly nonzero ptp, without overflowing
        // the subtraction when opposite finite extremes are encountered.
        if maximum > minimum {
            return Ok(true);
        }
    }
    Ok(false)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "admitted row counts are memory-bounded; legacy means divide in f64"
)]
fn centered(input: &Dense, work: &Work<'_>) -> Result<DMatrix<f64>> {
    let count = work.elements(input.rows, input.columns)?;
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| Error::Budget)?;
    values.resize(count, 0.0);
    // nalgebra owns a column-major buffer; avoid another row-major copy.
    for column in 0..input.columns {
        work.check()?;
        let mut total = 0.0;
        for row in 0..input.rows {
            if row % 1024 == 0 {
                work.check()?;
            }
            total += input.row(row)[column];
        }
        let mean = total / input.rows as f64;
        if !mean.is_finite() {
            return Err(Error::Invalid("nonfinite PCA mean"));
        }
        for row in 0..input.rows {
            if row % 1024 == 0 {
                work.check()?;
            }
            let value = input.row(row)[column] - mean;
            if !value.is_finite() {
                return Err(Error::Invalid("nonfinite centered PCA input"));
            }
            values[column * input.rows + row] = value;
        }
    }
    Ok(DMatrix::from_vec(input.rows, input.columns, values))
}

/// Preserve original row order and pad a missing second component with zeros.
/// Distinct singular vectors use the legacy V-based sign convention. A tied
/// singular subspace (especially at the two-component cutoff) has no unique
/// cross-library basis; the recipe identifies this Rust numerical engine.
pub(super) fn pca(input: &Dense, seed: u32, work: &Work<'_>) -> Result<(Dense, Projection)> {
    work.check()?;
    let count = work.elements(input.rows, input.columns)?;
    if input.values.len() != count {
        return Err(Error::Invalid("PCA matrix dimensions differ"));
    }
    for (index, value) in input.values.iter().enumerate() {
        if index % 1024 == 0 {
            work.check()?;
        }
        if !value.is_finite() {
            return Err(Error::Invalid("PCA input must be finite"));
        }
    }
    let output_bytes = input
        .rows
        .checked_mul(2)
        .and_then(|n| n.checked_add(input.values.capacity()))
        .and_then(|n| n.checked_mul(size_of::<f64>()))
        .ok_or(Error::Budget)?;
    work.allocation(output_bytes)?;
    let mut output = Dense::zeros(input.rows, 2, work)?;
    let mut settings = Projection {
        method: ProjectionMethod::Pca,
        seed,
        ..Projection::default()
    };
    if input.rows <= 1 || !varied(input, work)? {
        settings.fitted = false;
        settings.reason = Some(if input.rows <= 1 {
            ProjectionReason::InsufficientUnits
        } else {
            ProjectionReason::InsufficientVariation
        });
        return Ok((output, settings));
    }
    work.allocation(footprint(
        input.rows,
        input.columns,
        input.values.capacity(),
    )?)?;
    let matrix = centered(input, work)?;
    work.check()?;
    // max_niter=0 would be unbounded. This backend has no cancellation hook:
    // the caller retains admission until it finishes, even after disconnection.
    let svd = SVD::try_new(matrix, true, true, f64::EPSILON * 5.0, 10_000)
        .ok_or(Error::Invalid("PCA SVD did not converge"))?;
    work.check()?;
    let left = svd.u.ok_or(Error::Invalid("missing PCA left vectors"))?;
    let right = svd.v_t.ok_or(Error::Invalid("missing PCA right vectors"))?;
    for component in 0..2.min(input.rows).min(input.columns) {
        work.check()?;
        let singular = svd.singular_values[component];
        if !singular.is_finite() || singular < 0.0 {
            return Err(Error::Invalid("invalid PCA singular value"));
        }
        let mut largest = 0.0_f64;
        let mut selected = 0.0;
        for column in 0..input.columns {
            if column % 1024 == 0 {
                work.check()?;
            }
            let value = right[(component, column)];
            if !value.is_finite() {
                return Err(Error::Invalid("nonfinite PCA right vector"));
            }
            if value.abs() > largest {
                largest = value.abs();
                selected = value;
            }
        }
        for row in 0..input.rows {
            if row % 1024 == 0 {
                work.check()?;
            }
            let oriented = if selected < 0.0 {
                -left[(row, component)]
            } else {
                left[(row, component)]
            };
            let value = oriented * singular;
            if !value.is_finite() {
                return Err(Error::Invalid("nonfinite PCA coordinate"));
            }
            output.values[row * 2 + component] = value;
        }
    }
    Ok((output, settings))
}

#[cfg(test)]
mod tests;
