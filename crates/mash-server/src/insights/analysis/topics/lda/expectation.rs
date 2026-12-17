//! sklearn1.9.1's positive-argument AS103 digamma approximation (BSD-3-Clause).
//! Match its concrete approximation instead of substituting a special-function backend.
//! Retained upstream notices: `../../THIRD_PARTY_NOTICES.txt`.
use super::super::{Error, Result, Work, matrix::Dense};

#[expect(
    clippy::approx_constant,
    reason = "Preserve the pinned sklearn AS103 coefficient verbatim"
)]
pub(super) fn psi(mut x: f64) -> f64 {
    if x <= 1e-6 {
        return -0.577_215_664_901_532_9 - 1.0 / x;
    }
    let mut result = 0.0;
    while x < 6.0 {
        result -= 1.0 / x;
        x += 1.0;
    }
    let mut r = 1.0 / x;
    result += x.ln() - 0.5 * r;
    r *= r;
    result -= r * ((1.0 / 12.0) - r * ((1.0 / 120.0) - r * (1.0 / 252.0)));
    result
}

/// Adds the prior in place, then computes exp(E[log theta]).
pub(super) fn row(values: &mut [f64], prior: f64, output: &mut [f64]) -> Result<()> {
    let mut total = 0.0;
    for value in values.iter_mut() {
        *value += prior;
        total += *value;
    }
    if !total.is_finite() || total <= 0.0 || values.iter().any(|value| *value <= 0.0) {
        return Err(Error::Invalid("invalid LDA Dirichlet parameters"));
    }
    let psi_total = psi(total);
    for (out, value) in output.iter_mut().zip(values) {
        *out = (psi(*value) - psi_total).exp();
    }
    Ok(())
}

pub(in super::super) fn matrix(values: &Dense, work: &Work<'_>) -> Result<Dense> {
    let mut result = Dense::zeros(values.rows, values.columns, work)?;
    for index in 0..values.rows {
        work.check()?;
        let source = values.row(index);
        let total: f64 = source.iter().sum();
        if !total.is_finite() || total <= 0.0 || source.iter().any(|value| *value <= 0.0) {
            return Err(Error::Invalid("invalid LDA Dirichlet parameters"));
        }
        let psi_total = psi(total);
        for (out, value) in result.values[index * values.columns..(index + 1) * values.columns]
            .iter_mut()
            .zip(source)
        {
            *out = (psi(*value) - psi_total).exp();
        }
    }
    Ok(result)
}
