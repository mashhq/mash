//! Finite nonnegative `CPython` 3.12.13 `math_fsum`, retaining halfway correction.
//! Source and complete retained license: `../../THIRD_PARTY_NOTICES.txt`.
use super::{Error, Result, Work};

#[expect(
    clippy::float_cmp,
    reason = "CPython's half-even correction requires an exact IEEE equality, not a tolerance"
)]
pub(super) fn sum(values: impl IntoIterator<Item = f64>, work: &Work<'_>) -> Result<f64> {
    work.check()?;
    let mut partials = Vec::<f64>::new();
    for mut value in values {
        work.check()?;
        if !value.is_finite() || value < 0.0 {
            return Err(Error::Invalid(
                "phase support requires finite nonnegative weights",
            ));
        }
        let mut used = 0;
        for index in 0..partials.len() {
            work.check()?;
            let mut other = partials[index];
            if value.abs() < other.abs() {
                std::mem::swap(&mut value, &mut other);
            }
            let high = value + other;
            let low = other - (high - value);
            if low != 0.0 {
                partials[used] = low;
                used += 1;
            }
            value = high;
        }
        partials.truncate(used);
        if !value.is_finite() {
            return Err(Error::Invalid("intermediate overflow in phase support"));
        }
        if value != 0.0 {
            work.allocation(partials.len().saturating_add(1).saturating_mul(16))?;
            partials.push(value);
        }
    }
    let mut high = partials.pop().unwrap_or(0.0);
    let mut low = 0.0;
    while let Some(other) = partials.pop() {
        work.check()?;
        let previous = high;
        high = previous + other;
        low = other - (high - previous);
        if low != 0.0 {
            break;
        }
    }
    if partials
        .last()
        .is_some_and(|last| (low < 0.0 && *last < 0.0) || (low > 0.0 && *last > 0.0))
    {
        let correction = low * 2.0;
        let rounded = high + correction;
        if correction == rounded - high {
            high = rounded;
        }
    }
    Ok(high)
}
