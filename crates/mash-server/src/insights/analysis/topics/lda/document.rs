//! Sparse batch-LDA E-step; document/word matrices are never densified.
//! Adapted sklearn1.9.1 routines; retained notices: `../../THIRD_PARTY_NOTICES.txt`.
use super::super::{
    Error, Result, Work,
    matrix::{Csr, Dense},
    random::RandomState,
};
use super::expectation;

pub(in super::super) fn distribution(
    matrix: &Csr,
    components: &Dense,
    mut random: Option<&mut RandomState>,
    collect: bool,
    work: &Work<'_>,
) -> Result<(Dense, Option<Dense>)> {
    let k = components.rows;
    let prior = 1.0 / f64::from(u32::try_from(k).map_err(|_| Error::Budget)?);
    let mut gamma = Dense::zeros(matrix.rows, k, work)?;
    // NumPy initializes the entire C-order N*k array before visiting any documents.
    for (index, value) in gamma.values.iter_mut().enumerate() {
        if index % 1024 == 0 {
            work.check()?;
        }
        *value = if let Some(random) = random.as_mut() {
            random.lda_gamma(work)?
        } else {
            1.0
        };
    }
    let mut exp_gamma = expectation::matrix(&gamma, work)?;
    let mut stats = if collect {
        Some(Dense::zeros(k, matrix.columns, work)?)
    } else {
        None
    };
    let mut next = Dense::zeros(1, k, work)?;
    let longest = matrix
        .offsets
        .windows(2)
        .map(|p| p[1] - p[0])
        .max()
        .unwrap_or(0);
    let mut phi = Dense::zeros(1, longest, work)?;
    for row in 0..matrix.rows {
        work.check()?;
        let start = row * k;
        let current = &mut gamma.values[start..start + k];
        let exp = &mut exp_gamma.values[start..start + k];
        for _ in 0..100 {
            work.check()?;
            norm_phi(matrix, row, components, exp, &mut phi.values, work)?;
            next.values.fill(0.0);
            for (position, (column, count)) in matrix.row(row).enumerate() {
                if position % 1024 == 0 {
                    work.check()?;
                }
                let ratio = count / phi.values[position];
                for topic in 0..k {
                    next.values[topic] +=
                        ratio * components.values[topic * matrix.columns + column];
                }
            }
            for (value, exp) in next.values.iter_mut().zip(exp.iter()) {
                *value *= exp;
            }
            expectation::row(&mut next.values, prior, exp)?;
            let change: f64 = next
                .values
                .iter()
                .zip(current.iter())
                .map(|(a, b)| (a - b).abs())
                .sum();
            current.copy_from_slice(&next.values);
            if change / f64::from(u32::try_from(k).map_err(|_| Error::Budget)?) < 1e-3 {
                break;
            }
        }
        if let Some(stats) = stats.as_mut() {
            norm_phi(matrix, row, components, exp, &mut phi.values, work)?;
            for (position, (column, count)) in matrix.row(row).enumerate() {
                if position % 1024 == 0 {
                    work.check()?;
                }
                let ratio = count / phi.values[position];
                for topic in 0..k {
                    stats.values[topic * matrix.columns + column] += exp[topic] * ratio;
                }
            }
        }
    }
    if let Some(stats) = stats.as_mut() {
        for (index, (value, component)) in
            stats.values.iter_mut().zip(&components.values).enumerate()
        {
            if index % 8192 == 0 {
                work.check()?;
            }
            *value *= component;
        }
    }
    if gamma
        .values
        .iter()
        .chain(stats.iter().flat_map(|s| &s.values))
        .any(|value| !value.is_finite() || *value < 0.0)
    {
        return Err(Error::Invalid("nonfinite LDA document distribution"));
    }
    Ok((gamma, stats))
}

fn norm_phi(
    matrix: &Csr,
    row: usize,
    components: &Dense,
    exp: &[f64],
    phi: &mut [f64],
    work: &Work<'_>,
) -> Result<()> {
    for (position, (column, _)) in matrix.row(row).enumerate() {
        if position % 1024 == 0 {
            work.check()?;
        }
        let mut total = 0.0;
        for (topic, value) in exp.iter().enumerate() {
            total += value * components.values[topic * matrix.columns + column];
        }
        phi[position] = total + f64::EPSILON;
        if !phi[position].is_finite() || phi[position] <= 0.0 {
            return Err(Error::Invalid("invalid LDA normalization"));
        }
    }
    Ok(())
}
