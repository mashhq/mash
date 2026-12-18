//! Cyclic coordinate descent for the genuine Frobenius NMF pipeline.
//! Update order/stopping follow sklearn1.9.1 `_nmf.py` and `_cdnmf_fast.pyx` (BSD-3-Clause).
//! Retained upstream notices: `../THIRD_PARTY_NOTICES.txt`.
use super::matrix::{Csr, Dense, gram};
use super::{Error, Result, Work};

pub(super) struct Fit {
    pub weights: Dense,
    pub components: Dense,
    pub iterations: usize,
    #[cfg(test)]
    pub violations: Vec<f64>,
}

/// Genuine initialized NMF entry, private until the canonical service dispatcher owns it.
pub(super) fn initialized(matrix: &Csr, k: usize, seed: u32, work: &Work<'_>) -> Result<Fit> {
    let (weights, components) = super::initialize::factors(matrix, k, seed, work)?;
    fit(matrix, weights, components, 500, 1e-4, work)
}

/// Private supplied-factor kernel for the pending initialized `NNDSVDa` entry.
pub(super) fn fit(
    matrix: &Csr,
    mut weights: Dense,
    components: Dense,
    limit: usize,
    tolerance: f64,
    work: &Work<'_>,
) -> Result<Fit> {
    work.check()?;
    let k = weights.columns;
    if k == 0
        || matrix.rows != weights.rows
        || components.rows != k
        || components.columns != matrix.columns
        || limit == 0
        || limit > 500
        || !tolerance.is_finite()
        || tolerance < 0.0
    {
        return Err(Error::Invalid("invalid NMF dimensions or stopping limit"));
    }
    // Admit the aggregate live factor/product/Gram footprint before scratch allocation.
    let elements = matrix
        .rows
        .checked_add(matrix.columns)
        .and_then(|n| n.checked_mul(k))
        .and_then(|n| n.checked_mul(3))
        .and_then(|n| n.checked_add(k.checked_mul(k)?))
        .ok_or(Error::Budget)?;
    work.allocation(elements.checked_mul(8).ok_or(Error::Budget)?)?;
    let mut ht = components.transpose(work)?;
    drop(components);
    let mut products_w = Dense::zeros(matrix.rows, k, work)?;
    let mut products_h = Dense::zeros(matrix.columns, k, work)?;
    let mut squared = Dense::zeros(k, k, work)?;
    let mut initial = 0.0;
    let mut violations = Vec::new();
    violations
        .try_reserve_exact(limit)
        .map_err(|_| Error::Budget)?;
    for iteration in 0..limit {
        work.check()?;
        gram(&ht, &mut squared, work)?;
        matrix.multiply(&ht, &mut products_w, false, work)?;
        let mut violation = update(&mut weights, &squared, &products_w, work)?;
        gram(&weights, &mut squared, work)?;
        matrix.multiply(&weights, &mut products_h, true, work)?;
        violation += update(&mut ht, &squared, &products_h, work)?;
        if !violation.is_finite() {
            return Err(Error::Invalid("nonfinite NMF violation"));
        }
        violations.push(violation);
        if iteration == 0 {
            initial = violation;
        }
        if initial == 0.0 || violation / initial <= tolerance {
            break;
        }
    }
    Ok(Fit {
        weights,
        components: ht.transpose(work)?,
        iterations: violations.len(),
        #[cfg(test)]
        violations,
    })
}

/// Gauss–Seidel: each component sees the already-updated coordinates of its row.
fn update(factor: &mut Dense, squared: &Dense, products: &Dense, work: &Work<'_>) -> Result<f64> {
    let k = factor.columns;
    let mut violation = 0.0;
    for component in 0..k {
        work.check()?;
        let hessian = squared.values[component * k + component];
        for row in 0..factor.rows {
            if row % 1024 == 0 {
                work.check()?;
            }
            let index = row * k + component;
            let mut gradient = -products.values[index];
            for other in 0..k {
                gradient += squared.values[component * k + other] * factor.values[row * k + other];
            }
            if !gradient.is_finite() {
                return Err(Error::Invalid("nonfinite NMF gradient"));
            }
            let projected = if factor.values[index] == 0.0 {
                gradient.min(0.0)
            } else {
                gradient
            };
            violation += projected.abs();
            if hessian != 0.0 {
                let value = (factor.values[index] - gradient / hessian).max(0.0);
                if !value.is_finite() {
                    return Err(Error::Invalid("nonfinite NMF coordinate"));
                }
                factor.values[index] = value;
            }
        }
    }
    Ok(violation)
}
