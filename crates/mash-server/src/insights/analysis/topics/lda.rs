//! Genuine count-based batch variational Bayes LDA, matching the existing 50-pass method.
//! Adapted sklearn1.9.1 routines; retained notices: `../THIRD_PARTY_NOTICES.txt`.
pub(super) mod document;
pub(super) mod expectation;
use super::{
    Error, Result, Work,
    matrix::{Csr, Dense},
    random::RandomState,
};

pub(super) struct Fit {
    pub weights: Dense,
    pub components: Dense,
    pub iterations: usize,
}

/// Private until the canonical authorized dispatcher owns the numerical core.
pub(super) fn initialized(matrix: &Csr, k: usize, seed: u32, work: &Work<'_>) -> Result<Fit> {
    batch(matrix, k, seed, 50, work)
}

pub(super) fn batch(
    matrix: &Csr,
    k: usize,
    seed: u32,
    iterations: usize,
    work: &Work<'_>,
) -> Result<Fit> {
    work.check()?;
    if k == 0 || k > matrix.rows.min(matrix.columns).min(50) || iterations == 0 || iterations > 50 {
        return Err(Error::Invalid("invalid LDA dimensions or iteration limit"));
    }
    // Include components/expectations/stats, gamma/expectations, and row scratch.
    let elements = matrix
        .columns
        .checked_mul(4)
        .and_then(|n| n.checked_add(matrix.rows.checked_mul(2)?))
        .and_then(|n| n.checked_mul(k))
        .and_then(|n| n.checked_add(matrix.values.len()))
        .ok_or(Error::Budget)?;
    work.allocation(elements.checked_mul(8).ok_or(Error::Budget)?)?;
    let prior = 1.0 / f64::from(u32::try_from(k).map_err(|_| Error::Budget)?);
    let mut random = RandomState::new(seed);
    let mut components = Dense::zeros(k, matrix.columns, work)?;
    for value in &mut components.values {
        *value = random.lda_gamma(work)?;
    }
    for _ in 0..iterations {
        work.check()?;
        let exp = expectation::matrix(&components, work)?;
        let (_, stats) = document::distribution(matrix, &exp, Some(&mut random), true, work)?;
        let mut stats = stats.ok_or(Error::Invalid("missing LDA sufficient statistics"))?;
        for value in &mut stats.values {
            *value += prior;
        }
        components = stats;
    }
    let exp = expectation::matrix(&components, work)?;
    let (mut weights, _) = document::distribution(matrix, &exp, None, false, work)?;
    for row in 0..weights.rows {
        work.check()?;
        let values = &mut weights.values[row * k..(row + 1) * k];
        let total: f64 = values.iter().sum();
        if !total.is_finite() || total <= 0.0 {
            return Err(Error::Invalid("invalid LDA mixture total"));
        }
        for value in values {
            *value /= total;
        }
    }
    Ok(Fit {
        weights,
        components,
        iterations,
    })
}
