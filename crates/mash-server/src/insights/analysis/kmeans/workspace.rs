//! Simultaneous allocation admission, input centering and reusable fit buffers.
use super::{Dense, Error, RandomState, Result, Work, finite, initialize, poll, zeros};
use crate::insights::analysis::terms::sum_values;

pub(super) struct Workspace {
    pub input: Dense,
    pub mean: Vec<f64>,
    pub norms: Vec<f64>,
    pub centers: Dense,
    pub next: Dense,
    pub best: Dense,
    pub labels: Vec<usize>,
    pub previous: Vec<usize>,
    pub best_labels: Vec<usize>,
    pub weights: Vec<f64>,
    pub shifts: Vec<f64>,
    pub mapping: Vec<usize>,
    pub closest: Vec<f64>,
    pub candidate: Vec<f64>,
    pub best_candidate: Vec<f64>,
    pub candidates: Vec<usize>,
    pub indices: Vec<usize>,
    pub distances: Vec<f64>,
    pub relocated: Vec<bool>,
}

impl Workspace {
    pub fn new(input: &Dense, clusters: usize, work: &Work<'_>) -> Result<Self> {
        work.check()?;
        let (rows, columns) = (input.rows, input.columns);
        if rows == 0 || columns == 0 || clusters == 0 || clusters > rows {
            return Err(Error::Invalid("invalid KMeans dimensions"));
        }
        let entries = rows.checked_mul(columns).ok_or(Error::Budget)?;
        if input.values.len() != entries {
            return Err(Error::Invalid("invalid KMeans dense storage"));
        }
        u32::try_from(rows).map_err(|_| Error::Budget)?;
        u32::try_from(columns).map_err(|_| Error::Budget)?;
        admit(input, clusters, work)?;
        for (index, value) in input.values.iter().enumerate() {
            poll(index, work)?;
            if !value.is_finite() {
                return Err(Error::Invalid("nonfinite KMeans input"));
            }
        }
        Ok(Self {
            input: Dense::zeros(rows, columns, work)?,
            mean: zeros(columns)?,
            norms: zeros(rows)?,
            centers: Dense::zeros(clusters, columns, work)?,
            next: Dense::zeros(clusters, columns, work)?,
            best: Dense::zeros(clusters, columns, work)?,
            labels: zeros(rows)?,
            previous: zeros(rows)?,
            best_labels: zeros(rows)?,
            weights: zeros(clusters)?,
            shifts: zeros(clusters)?,
            mapping: zeros(clusters * 2)?,
            closest: zeros(rows)?,
            candidate: zeros(rows)?,
            best_candidate: zeros(rows)?,
            candidates: zeros(trials(clusters)?)?,
            indices: zeros(clusters)?,
            distances: zeros(rows)?,
            relocated: zeros(rows)?,
        })
    }

    pub fn prepare(&mut self, input: &Dense, tolerance: f64, work: &Work<'_>) -> Result<f64> {
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err(Error::Invalid("invalid KMeans tolerance"));
        }
        let n = f64::from(u32::try_from(input.rows).map_err(|_| Error::Budget)?);
        // NumPy's axis-0 reduction is sequential for a C-order 2D array.
        for row in 0..input.rows {
            poll(row, work)?;
            for (column, mean) in self.mean.iter_mut().enumerate() {
                poll(column, work)?;
                *mean += input.row(row)[column];
            }
        }
        for mean in &mut self.mean {
            *mean = finite(*mean / n)?;
        }
        // Reuse a center row for population variances, before mean subtraction.
        let variance = &mut self.next.values[..input.columns];
        for row in 0..input.rows {
            poll(row, work)?;
            for column in 0..input.columns {
                poll(column, work)?;
                let offset = input.row(row)[column] - self.mean[column];
                self.input.values[row * input.columns + column] = finite(offset)?;
                variance[column] += offset * offset;
            }
        }
        for value in variance.iter_mut() {
            *value = finite(*value / n)?;
        }
        let dimensions = f64::from(u32::try_from(input.columns).map_err(|_| Error::Budget)?);
        let scaled = finite(sum_values(variance, work)? / dimensions * tolerance)?;
        for row in 0..input.rows {
            poll(row, work)?;
            self.norms[row] = initialize::dot(self.input.row(row), self.input.row(row), work)?;
        }
        Ok(scaled)
    }

    pub fn initialize(
        &mut self,
        explicit: Option<&Dense>,
        random: &mut RandomState,
        work: &Work<'_>,
    ) -> Result<()> {
        if let Some(explicit) = explicit {
            if explicit.rows != self.centers.rows
                || explicit.columns != self.centers.columns
                || explicit.values.len() != self.centers.values.len()
            {
                return Err(Error::Invalid("invalid KMeans initial centers"));
            }
            for row in 0..explicit.rows {
                poll(row, work)?;
                for column in 0..explicit.columns {
                    poll(column, work)?;
                    self.centers.values[row * explicit.columns + column] =
                        finite(explicit.row(row)[column] - self.mean[column])?;
                }
            }
            Ok(())
        } else {
            initialize::seed(self, random, work)
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "positive logarithm of a checked u32 count is at most 23"
)]
fn trials(clusters: usize) -> Result<usize> {
    let k = u32::try_from(clusters).map_err(|_| Error::Budget)?;
    Ok(2 + f64::from(k).ln() as usize)
}

/// Includes the actual borrowed input capacity. Output moves the best buffers;
/// no second output copy, N×N matrix or ten retained numerical runs is allocated.
pub(super) fn bytes(input: &Dense, clusters: usize) -> Result<usize> {
    let centers = clusters.checked_mul(input.columns).ok_or(Error::Budget)?;
    let mut total = 0_usize;
    for (count, width) in [
        (input.values.capacity(), size_of::<f64>()),
        (
            input.rows.checked_mul(input.columns).ok_or(Error::Budget)?,
            8,
        ),
        (input.columns, 8),
        (centers.checked_mul(3).ok_or(Error::Budget)?, 8),
        (input.rows.checked_mul(5).ok_or(Error::Budget)?, 8),
        (
            input.rows.checked_mul(3).ok_or(Error::Budget)?,
            size_of::<usize>(),
        ),
        (clusters.checked_mul(2).ok_or(Error::Budget)?, 8),
        (
            clusters.checked_mul(3).ok_or(Error::Budget)?,
            size_of::<usize>(),
        ),
        (trials(clusters)?, size_of::<usize>()),
        (input.rows, size_of::<bool>()),
    ] {
        total = total
            .checked_add(count.checked_mul(width).ok_or(Error::Budget)?)
            .ok_or(Error::Budget)?;
    }
    Ok(total)
}

fn admit(input: &Dense, clusters: usize, work: &Work<'_>) -> Result<()> {
    work.allocation(bytes(input, clusters)?)
}
