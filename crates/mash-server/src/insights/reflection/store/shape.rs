//! Original stored-model constraints, separate from canonical citation checks.
use super::{Error, Result, Work, saved};
use mash_protocol::insights::reflection::{Context, Pushback, Writeup};

fn invalid() -> Error {
    Error::InvalidReflection("The saved reflection format is unsupported.")
}

pub(in super::super) fn writeup_shape(value: &Writeup, work: &Work<'_>) -> Result<()> {
    work.check()?;
    if value.format_version != 2 {
        return Err(invalid());
    }
    super::super::period::resolve(&value.period, work).map_err(saved::period_error)?;
    for automation in &value.automations {
        work.check()?;
        if automation.based_on.n == 0 {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(in super::super) fn pushback_shape(value: &Pushback, work: &Work<'_>) -> Result<()> {
    work.check()?;
    if value.scores.len() > 12_000
        || !(0.0..=1.0).contains(&value.threshold)
        || !(1..=200).contains(&value.model.chars().take(201).count())
        || !(1..=128).contains(&value.scorer.chars().take(129).count())
    {
        return Err(invalid());
    }
    for score in &value.scores {
        work.check()?;
        if !(0.0..=1.0).contains(&score.score)
            || score
                .input
                .as_ref()
                .is_some_and(|input| !(1..=128).contains(&input.chars().take(129).count()))
        {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) fn context_shape(value: &Context, work: &Work<'_>) -> Result<()> {
    work.check()?;
    if value.format_version != 2 {
        return Err(invalid());
    }
    super::super::period::resolve(&value.period, work).map_err(saved::period_error)?;
    if let Some(friction) = &value.friction {
        for sample in &friction.sample {
            work.check()?;
            if !(0.0..=1.0).contains(&sample.score) {
                return Err(invalid());
            }
        }
    }
    Ok(())
}
