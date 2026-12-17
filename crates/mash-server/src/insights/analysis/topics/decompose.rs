//! Sparse randomized SVD with LU power normalization and a thin projected SVD.
//! Follows sklearn1.9.1 extmath's algorithm; nalgebra is the decomposition backend.
//! Retained upstream notices: `../THIRD_PARTY_NOTICES.txt`.
use super::{Error, Result, Work, matrix::Csr, random::RandomState};
use nalgebra::{DMatrix, linalg::SVD};

pub(super) struct Decomposition {
    pub left: DMatrix<f64>,
    pub singular: Vec<f64>,
    pub right: DMatrix<f64>,
}

fn zeros(rows: usize, columns: usize, work: &Work<'_>) -> Result<DMatrix<f64>> {
    let count = work.elements(rows, columns)?;
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| Error::Budget)?;
    values.resize(count, 0.0);
    Ok(DMatrix::from_vec(rows, columns, values))
}

/// A or A^T times a thin signed sketch. Never materializes the sparse matrix.
fn product(
    matrix: &Csr,
    input: &DMatrix<f64>,
    transpose: bool,
    work: &Work<'_>,
) -> Result<DMatrix<f64>> {
    let (from, to) = if transpose {
        (matrix.rows, matrix.columns)
    } else {
        (matrix.columns, matrix.rows)
    };
    if input.nrows() != from {
        return Err(Error::Invalid("sketch product dimensions differ"));
    }
    let mut result = zeros(to, input.ncols(), work)?;
    for row in 0..matrix.rows {
        if row % 128 == 0 {
            work.check()?;
        }
        for (column, value) in matrix.row(row) {
            let (source, target) = if transpose {
                (row, column)
            } else {
                (column, row)
            };
            for component in 0..input.ncols() {
                result[(target, component)] += value * input[(source, component)];
            }
        }
    }
    finite(&result)?;
    Ok(result)
}

fn finite(matrix: &DMatrix<f64>) -> Result<()> {
    if matrix.iter().any(|value| !value.is_finite()) {
        return Err(Error::Invalid("nonfinite decomposition"));
    }
    Ok(())
}

fn lu_basis(matrix: DMatrix<f64>, work: &Work<'_>) -> Result<DMatrix<f64>> {
    work.check()?;
    let lu = matrix.lu();
    let mut lower = lu.l();
    // nalgebra stores P A = L U; SciPy permute_l requires P^-1 L.
    lu.p().inv_permute_rows(&mut lower);
    work.check()?;
    finite(&lower)?;
    Ok(lower)
}

pub(super) fn randomized(
    matrix: &Csr,
    k: usize,
    seed: u32,
    work: &Work<'_>,
) -> Result<Decomposition> {
    work.check()?;
    let smaller = matrix.rows.min(matrix.columns);
    if k == 0 || k > smaller || k > 50 {
        return Err(Error::Invalid("invalid decomposition rank"));
    }
    let transpose = matrix.rows < matrix.columns;
    let width = k + 10;
    // Include simultaneously live sketches, projected factors and decomposition copies.
    // Public safe nalgebra APIs allocate internally; admit their conservative footprint.
    let footprint = matrix
        .rows
        .checked_add(matrix.columns)
        .and_then(|n| n.checked_mul(width))
        .and_then(|n| n.checked_mul(10))
        .and_then(|n| n.checked_mul(8))
        .ok_or(Error::Budget)?;
    work.allocation(footprint)?;
    let mut random = RandomState::new(seed);
    let mut sketch = zeros(smaller, width, work)?;
    // NumPy fills the normal array in C order, regardless of our column-major storage.
    for row in 0..smaller {
        if row % 128 == 0 {
            work.check()?;
        }
        for column in 0..width {
            sketch[(row, column)] = random.normal(work)?;
        }
    }
    let iterations = if k < smaller / 10 + usize::from(smaller % 10 != 0) {
        7
    } else {
        4
    };
    for _ in 0..iterations {
        sketch = lu_basis(product(matrix, &sketch, transpose, work)?, work)?;
        sketch = lu_basis(product(matrix, &sketch, !transpose, work)?, work)?;
    }
    work.check()?;
    let basis = product(matrix, &sketch, transpose, work)?.qr().q();
    drop(sketch);
    work.check()?;
    let projected = product(matrix, &basis, !transpose, work)?.transpose();
    // Finite cap avoids the backend's max_niter=0 (unbounded) API mode.
    let svd = SVD::try_new(projected, true, true, f64::EPSILON * 5.0, 10_000)
        .ok_or(Error::Invalid("projected SVD did not converge"))?;
    work.check()?;
    let u = svd
        .u
        .ok_or(Error::Invalid("missing left singular vectors"))?;
    let v = svd
        .v_t
        .ok_or(Error::Invalid("missing right singular vectors"))?;
    let mut left = zeros(basis.nrows(), k, work)?;
    for row in 0..basis.nrows() {
        if row % 128 == 0 {
            work.check()?;
        }
        for column in 0..k {
            left[(row, column)] = (0..basis.ncols())
                .map(|i| basis[(row, i)] * u[(i, column)])
                .sum();
        }
    }
    let mut right = zeros(k, v.ncols(), work)?;
    for row in 0..k {
        for column in 0..v.ncols() {
            right[(row, column)] = v[(row, column)];
        }
    }
    orient(&mut left, &mut right, transpose, work)?;
    finite(&left)?;
    finite(&right)?;
    let singular: Vec<_> = svd.singular_values.iter().take(k).copied().collect();
    if singular
        .iter()
        .any(|value| !value.is_finite() || *value < 0.0)
    {
        return Err(Error::Invalid("invalid singular values"));
    }
    if transpose {
        Ok(Decomposition {
            left: right.transpose(),
            singular,
            right: left.transpose(),
        })
    } else {
        Ok(Decomposition {
            left,
            singular,
            right,
        })
    }
}

/// Resolve signs from the original matrix's U, including the wide-input path.
fn orient(
    left: &mut DMatrix<f64>,
    right: &mut DMatrix<f64>,
    transpose: bool,
    work: &Work<'_>,
) -> Result<()> {
    for component in 0..left.ncols() {
        work.check()?;
        let length = if transpose {
            right.ncols()
        } else {
            left.nrows()
        };
        let mut largest = 0.0_f64;
        let mut selected = 0.0_f64;
        for index in 0..length {
            let value = if transpose {
                right[(component, index)]
            } else {
                left[(index, component)]
            };
            if value.abs() > largest {
                largest = value.abs();
                selected = value;
            }
        }
        if selected < 0.0 {
            for row in 0..left.nrows() {
                left[(row, component)] *= -1.0;
            }
            for column in 0..right.ncols() {
                right[(component, column)] *= -1.0;
            }
        }
    }
    Ok(())
}
