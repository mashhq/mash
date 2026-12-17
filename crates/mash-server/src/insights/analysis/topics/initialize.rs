//! `NNDSVDa`: nonnegative singular-vector splitting, cutoff, then sparse global mean fill.
//! Adapted sklearn1.9.1 routines; retained notices: `../THIRD_PARTY_NOTICES.txt`.
use super::{
    Error, Result, Work, decompose,
    matrix::{Csr, Dense},
};

pub(super) fn factors(
    matrix: &Csr,
    k: usize,
    seed: u32,
    work: &Work<'_>,
) -> Result<(Dense, Dense)> {
    let svd = decompose::randomized(matrix, k, seed, work)?;
    let mut w = Dense::zeros(matrix.rows, k, work)?;
    let mut h = Dense::zeros(k, matrix.columns, work)?;
    let leading = svd.singular[0].sqrt();
    for row in 0..matrix.rows {
        w.values[row * k] = leading * svd.left[(row, 0)].abs();
    }
    for column in 0..matrix.columns {
        h.values[column] = leading * svd.right[(0, column)].abs();
    }
    for component in 1..k {
        work.check()?;
        let norms = |positive: bool| {
            let part = |value: f64| {
                if positive {
                    value.max(0.0)
                } else {
                    (-value).max(0.0)
                }
            };
            let left = (0..matrix.rows)
                .map(|row| part(svd.left[(row, component)]).powi(2))
                .sum::<f64>()
                .sqrt();
            let right = (0..matrix.columns)
                .map(|column| part(svd.right[(component, column)]).powi(2))
                .sum::<f64>()
                .sqrt();
            (left, right)
        };
        let positive = norms(true);
        let negative = norms(false);
        let choose_positive = positive.0 * positive.1 > negative.0 * negative.1;
        let (left, right) = if choose_positive { positive } else { negative };
        let mass = left * right;
        if mass == 0.0 {
            return Err(Error::Invalid("zero NNDSVDa split norm"));
        }
        let scale = (svd.singular[component] * mass).sqrt();
        let part = |value: f64| {
            if choose_positive {
                value.max(0.0)
            } else {
                (-value).max(0.0)
            }
        };
        for row in 0..matrix.rows {
            if row % 1024 == 0 {
                work.check()?;
            }
            w.values[row * k + component] = scale * (part(svd.left[(row, component)]) / left);
        }
        for column in 0..matrix.columns {
            if column % 1024 == 0 {
                work.check()?;
            }
            h.values[component * matrix.columns + column] =
                scale * (part(svd.right[(component, column)]) / right);
        }
    }
    let cells = matrix
        .rows
        .checked_mul(matrix.columns)
        .ok_or(Error::Budget)?;
    let cells = u32::try_from(cells).map_err(|_| Error::Budget)?;
    // SciPy sparse mean scales stored entries before summing, including implicit zeros.
    let inverse = 1.0 / f64::from(cells);
    let mut average = 0.0;
    for chunk in matrix.values.chunks(8192) {
        work.check()?;
        average += chunk.iter().map(|value| value * inverse).sum::<f64>();
    }
    if !average.is_finite() {
        return Err(Error::Invalid("nonfinite matrix mean"));
    }
    for values in [&mut w.values, &mut h.values] {
        for (index, value) in values.iter_mut().enumerate() {
            if index % 8192 == 0 {
                work.check()?;
            }
            if *value < 1e-6 {
                *value = average;
            }
            if !value.is_finite() || *value < 0.0 {
                return Err(Error::Invalid("invalid NNDSVDa factor"));
            }
        }
    }
    Ok((w, h))
}
