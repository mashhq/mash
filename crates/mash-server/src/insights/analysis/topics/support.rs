//! Resolvable improvement over zero, invariant under reciprocal factor rescaling.
use super::matrix::{Csr, Dense, gram};
use super::{Error, Result, Work};

pub(super) fn supported(
    matrix: &Csr,
    weights: &Dense,
    components: &Dense,
    work: &Work<'_>,
) -> Result<Vec<bool>> {
    let k = components.rows;
    if weights.rows != matrix.rows || weights.columns != k || components.columns != matrix.columns {
        return Err(Error::Invalid("support dimensions differ"));
    }
    let ht = components.transpose(work)?;
    let mut squared = Dense::zeros(k, k, work)?;
    gram(&ht, &mut squared, work)?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(matrix.rows)
        .map_err(|_| Error::Budget)?;
    let mut products = Dense::zeros(1, k, work)?;
    for row in 0..matrix.rows {
        if row % 128 == 0 {
            work.check()?;
        }
        products.values.fill(0.0);
        let mut norm = 0.0;
        for (column, value) in matrix.row(row) {
            norm += value * value;
            for component in 0..k {
                products.values[component] += value * ht.values[column * k + component];
            }
        }
        let mut improvement = 0.0;
        for component in 0..k {
            let mut reconstruction = 0.0;
            for other in 0..k {
                reconstruction +=
                    weights.values[row * k + other] * squared.values[other * k + component];
            }
            improvement += weights.values[row * k + component]
                * (2.0 * products.values[component] - reconstruction);
        }
        if !norm.is_finite() || !improvement.is_finite() {
            return Err(Error::Invalid("nonfinite support improvement"));
        }
        result.push(improvement > f64::EPSILON * norm);
    }
    Ok(result)
}
