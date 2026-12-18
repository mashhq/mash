//! Decision input and output buffers coexist with the actual retained candidates.
use super::super::{Error, context_size::Size};
use super::{Found, Result, Work};
use mash_protocol::insights::reflection::Pushback;

/// The Pushback inline header and every actual nested Vec/String capacity, once.
pub(in super::super) fn input_bytes(scores: &Pushback, work: &Work<'_>) -> Result<usize> {
    let mut size = Size::new(size_of::<Pushback>(), work)?;
    size.string(&scores.model)?;
    size.string(&scores.scorer)?;
    size.vector(&scores.scores)?;
    for row in &scores.scores {
        size.reference(&row.reference)?;
        size.optional(row.input.as_ref())?;
    }
    Ok(size.bytes)
}

pub(in super::super) fn validate(scores: &Pushback, work: &Work<'_>) -> Result<()> {
    if !scores.threshold.is_finite()
        || !(0.0..=1.0).contains(&scores.threshold)
        || scores.scores.len() > 12_000
    {
        return Err(Error::InvalidDataset(
            "reflection scores require a finite threshold and at most 12000 probabilities",
        ));
    }
    for (value, limit) in [(&scores.model, 200), (&scores.scorer, 128)] {
        work.check()?;
        if value.is_empty() || value.chars().take(limit + 1).count() > limit {
            return Err(Error::InvalidDataset("invalid reflection scorer name"));
        }
    }
    for score in &scores.scores {
        work.check()?;
        if !score.score.is_finite() || !(0.0..=1.0).contains(&score.score) {
            return Err(Error::InvalidDataset(
                "reflection scores must be finite probabilities",
            ));
        }
        if score
            .input
            .as_ref()
            .is_some_and(|value| value.is_empty() || value.chars().take(129).count() > 128)
        {
            return Err(Error::InvalidDataset("invalid reflection score input"));
        }
    }
    Ok(())
}

pub(super) fn admit(found: &Found<'_, '_>, scores: &Pushback, work: &Work<'_>) -> Result<()> {
    let mut size = Size::new(found.ancestors(work)?, work)?;
    size.add(found.retained_bytes(work)?)?;
    size.add(input_bytes(scores, work)?)?;
    // Kept scores, rank/map buffers and their owned references may coexist.
    size.add(
        scores
            .scores
            .len()
            .checked_mul(512)
            .ok_or(super::super::topics::Error::Budget)?,
    )?;
    for candidate in &found.items {
        work.check()?;
        let row = candidate.prompt.message.row;
        size.add(
            row.source_id
                .len()
                .checked_add(row.chat_id.len())
                .and_then(|n| n.checked_add(row.id.len()))
                .and_then(|n| n.checked_add(2048))
                .and_then(|n| n.checked_mul(4))
                .ok_or(super::super::topics::Error::Budget)?,
        )?;
    }
    size.add(
        scores
            .model
            .len()
            .checked_add(scores.scorer.len())
            .and_then(|n| n.checked_mul(2))
            .ok_or(super::super::topics::Error::Budget)?,
    )?;
    validate(scores, work)
}
