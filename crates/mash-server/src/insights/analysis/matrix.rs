//! Checked CSR and small dense factor matrices; the document/term matrix stays sparse.
use super::{Error, Result, Work};

#[derive(Debug, Clone)]
pub(in super::super) struct Dense {
    pub rows: usize,
    pub columns: usize,
    pub values: Vec<f64>,
}

impl Dense {
    pub fn new(rows: usize, columns: usize, values: Vec<f64>, work: &Work<'_>) -> Result<Self> {
        if values.len() != work.elements(rows, columns)?
            || values
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err(Error::Invalid("invalid nonnegative dense matrix"));
        }
        Ok(Self {
            rows,
            columns,
            values,
        })
    }

    pub fn zeros(rows: usize, columns: usize, work: &Work<'_>) -> Result<Self> {
        let count = work.elements(rows, columns)?;
        let mut values = Vec::new();
        values.try_reserve_exact(count).map_err(|_| Error::Budget)?;
        values.resize(count, 0.0);
        Ok(Self {
            rows,
            columns,
            values,
        })
    }

    pub fn row(&self, row: usize) -> &[f64] {
        &self.values[row * self.columns..(row + 1) * self.columns]
    }

    pub fn transpose(&self, work: &Work<'_>) -> Result<Self> {
        let mut result = Self::zeros(self.columns, self.rows, work)?;
        for row in 0..self.rows {
            if row % 1024 == 0 {
                work.check()?;
            }
            for column in 0..self.columns {
                result.values[column * self.rows + row] = self.values[row * self.columns + column];
            }
        }
        Ok(result)
    }
}

#[derive(Debug, Clone)]
pub(in super::super) struct Csr {
    pub rows: usize,
    pub columns: usize,
    pub offsets: Vec<usize>,
    pub indices: Vec<usize>,
    pub values: Vec<f64>,
}

impl Csr {
    pub fn new(
        rows: usize,
        columns: usize,
        offsets: Vec<usize>,
        indices: Vec<usize>,
        values: Vec<f64>,
        work: &Work<'_>,
    ) -> Result<Self> {
        work.check()?;
        let bytes = offsets
            .len()
            .checked_add(indices.len())
            .and_then(|n| n.checked_add(values.len()))
            .and_then(|n| n.checked_mul(8))
            .ok_or(Error::Budget)?;
        work.allocation(bytes)?;
        if offsets.len() != rows.checked_add(1).ok_or(Error::Budget)?
            || offsets.first() != Some(&0)
            || offsets.last() != Some(&values.len())
            || indices.len() != values.len()
            || offsets.windows(2).any(|p| p[0] > p[1])
            || indices.iter().any(|index| *index >= columns)
            || values
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err(Error::Invalid("invalid nonnegative CSR matrix"));
        }
        let longest = offsets.windows(2).map(|p| p[1] - p[0]).max().unwrap_or(0);
        work.allocation(
            bytes
                .checked_add(
                    longest
                        .checked_mul(size_of::<usize>())
                        .ok_or(Error::Budget)?,
                )
                .ok_or(Error::Budget)?,
        )?;
        let mut scratch = Vec::new();
        scratch
            .try_reserve_exact(longest)
            .map_err(|_| Error::Budget)?;
        for (row, bounds) in offsets.windows(2).enumerate() {
            if row % 128 == 0 {
                work.check()?;
            }
            scratch.clear();
            scratch.extend_from_slice(&indices[bounds[0]..bounds[1]]);
            scratch.sort_unstable();
            if scratch.windows(2).any(|p| p[0] == p[1]) {
                return Err(Error::Invalid("duplicate CSR columns"));
            }
        }
        Ok(Self {
            rows,
            columns,
            offsets,
            indices,
            values,
        })
    }

    pub fn row(&self, row: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        let bounds = self.offsets[row]..self.offsets[row + 1];
        self.indices[bounds.clone()]
            .iter()
            .copied()
            .zip(self.values[bounds].iter().copied())
    }

    /// Remove zero-vocabulary rows only after the corpus DF/IDF has been fitted.
    pub fn retained(&self, keep: &[bool], work: &Work<'_>) -> Result<Self> {
        if keep.len() != self.rows {
            return Err(Error::Invalid("row mask dimensions differ"));
        }
        let rows = keep.iter().filter(|keep| **keep).count();
        let entries = keep
            .iter()
            .enumerate()
            .filter(|(_, keep)| **keep)
            .try_fold(0_usize, |count, (row, _)| {
                count
                    .checked_add(self.offsets[row + 1] - self.offsets[row])
                    .ok_or(Error::Budget)
            })?;
        let bytes = entries
            .checked_mul(16)
            .and_then(|n| n.checked_add(rows.checked_add(1)?.checked_mul(8)?))
            .ok_or(Error::Budget)?;
        work.allocation(bytes)?;
        let mut offsets = Vec::new();
        let mut indices = Vec::new();
        let mut values = Vec::new();
        offsets
            .try_reserve_exact(rows + 1)
            .map_err(|_| Error::Budget)?;
        indices
            .try_reserve_exact(entries)
            .map_err(|_| Error::Budget)?;
        values
            .try_reserve_exact(entries)
            .map_err(|_| Error::Budget)?;
        offsets.push(0);
        for (row, keep) in keep.iter().enumerate() {
            if row % 128 == 0 {
                work.check()?;
            }
            if !keep {
                continue;
            }
            let range = self.offsets[row]..self.offsets[row + 1];
            indices.extend_from_slice(&self.indices[range.clone()]);
            values.extend_from_slice(&self.values[range]);
            offsets.push(values.len());
        }
        Self::new(rows, self.columns, offsets, indices, values, work)
    }

    /// X times dense factors, without allocating a dense X or its transpose.
    pub fn multiply(
        &self,
        factors: &Dense,
        output: &mut Dense,
        transpose: bool,
        work: &Work<'_>,
    ) -> Result<()> {
        let (input_rows, output_rows) = if transpose {
            (self.rows, self.columns)
        } else {
            (self.columns, self.rows)
        };
        if factors.rows != input_rows
            || output.rows != output_rows
            || output.columns != factors.columns
        {
            return Err(Error::Invalid("sparse product dimensions differ"));
        }
        output.values.fill(0.0);
        let k = factors.columns;
        for row in 0..self.rows {
            if row % 128 == 0 {
                work.check()?;
            }
            for (column, value) in self.row(row) {
                let (from, to) = if transpose {
                    (row, column)
                } else {
                    (column, row)
                };
                for component in 0..k {
                    output.values[to * k + component] +=
                        value * factors.values[from * k + component];
                }
            }
        }
        if output.values.iter().any(|value| !value.is_finite()) {
            return Err(Error::Invalid("nonfinite sparse product"));
        }
        Ok(())
    }
}

/// A^T A, where A is a thin factor, not the document/term matrix.
pub(super) fn gram(factor: &Dense, output: &mut Dense, work: &Work<'_>) -> Result<()> {
    let k = factor.columns;
    if output.rows != k || output.columns != k {
        return Err(Error::Invalid("Gram dimensions differ"));
    }
    output.values.fill(0.0);
    for row in 0..factor.rows {
        if row % 1024 == 0 {
            work.check()?;
        }
        for left in 0..k {
            for right in 0..k {
                output.values[left * k + right] +=
                    factor.values[row * k + left] * factor.values[row * k + right];
            }
        }
    }
    if output.values.iter().any(|value| !value.is_finite()) {
        return Err(Error::Invalid("nonfinite Gram product"));
    }
    Ok(())
}
