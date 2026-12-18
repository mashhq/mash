//! `NumPy`'s contiguous f64 reduction order, including its 128-element blocks.
//! Source: numpy v2.5.5 `numpy/_core/src/umath/loops_utils.h.src` (`pairwise_sum`).
//! Retained license and source mapping: `../THIRD_PARTY_NOTICES.txt`.
use super::{Result, Work};

pub(in super::super) fn sum(values: &[f64], work: &Work<'_>) -> Result<f64> {
    Ok(0.0 + pairwise(values, work)?)
}

fn pairwise(values: &[f64], work: &Work<'_>) -> Result<f64> {
    work.check()?;
    if values.len() < 8 {
        return Ok(values.iter().fold(-0.0, |total, value| total + value));
    }
    if values.len() > 128 {
        let half = values.len() / 2;
        let split = half - half % 8;
        return Ok(pairwise(&values[..split], work)? + pairwise(&values[split..], work)?);
    }
    let mut lanes = [0.0; 8];
    lanes.copy_from_slice(&values[..8]);
    let end = values.len() - values.len() % 8;
    for block in values[8..end].as_chunks::<8>().0 {
        for (total, value) in lanes.iter_mut().zip(block) {
            *total += value;
        }
    }
    let total = ((lanes[0] + lanes[1]) + (lanes[2] + lanes[3]))
        + ((lanes[4] + lanes[5]) + (lanes[6] + lanes[7]));
    Ok(values[end..]
        .iter()
        .fold(total, |total, value| total + value))
}
