//! Checked small dense data shared by bounded analytical consumers.
pub(super) use super::csr::Csr;
use super::{Error, Result, Work};

#[derive(Debug, Clone)]
pub(in super::super) struct Dense {
    pub rows: usize,
    pub columns: usize,
    pub values: Vec<f64>,
}

impl Dense {
    #[cfg(test)]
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
}
