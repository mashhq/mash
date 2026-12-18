//! Existing checked sparse display vocabulary; no decomposition operations.
use super::{Error, Result, Work};

#[derive(Debug, Clone)]
pub(in super::super) struct Csr {
    #[cfg(test)]
    pub rows: usize,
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
            #[cfg(test)]
            rows,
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
}
