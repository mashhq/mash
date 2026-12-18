//! Same-scorer scores for other prompts precede every new score, bounded at 12000.
use super::{Pushback, Work, bounds, friction, store};
use crate::insights::reflection::{context_size::Size, topics};
use mash_protocol::insights::reflection::MessageRef;

fn named(reference: &MessageRef) -> (&str, &str, &str) {
    (
        &reference.source_id,
        &reference.chat_id,
        &reference.message_id,
    )
}

pub(in super::super::super) fn join(
    earlier: Option<&Pushback>,
    new: &Pushback,
    work: &Work<'_>,
) -> store::Result<Pushback> {
    super::super::super::store::pushback_shape(new, work)?;
    let mut size = Size::new(friction::input_bytes(new, work)?, work)?;
    if let Some(earlier) = earlier {
        super::super::super::store::pushback_shape(earlier, work)?;
        size.add(friction::input_bytes(earlier, work)?)?;
    }
    // All borrowed input capacity plus an upper bound for owned output clones.
    size.add(size.bytes)?;
    size.add(
        new.scores
            .len()
            .checked_mul(size_of::<(&str, &str, &str)>())
            .ok_or(topics::Error::Budget)?,
    )?;
    let matching = earlier.filter(|value| value.scorer == new.scorer);
    let tokens = matching
        .map_or(Some(new.input_tokens), |old| {
            old.input_tokens.checked_add(new.input_tokens)
        })
        .ok_or_else(bounds::invalid_tokens)?;
    let mut judged = Vec::new();
    judged
        .try_reserve_exact(new.scores.len())
        .map_err(|_| topics::Error::Budget)?;
    for score in &new.scores {
        work.check()?;
        judged.push(named(&score.reference));
    }
    judged.sort_unstable();
    let room = 12_000 - new.scores.len();
    let mut scores = Vec::new();
    let maximum = new.scores.len() + matching.map_or(0, |old| old.scores.len().min(room));
    scores
        .try_reserve_exact(maximum)
        .map_err(|_| topics::Error::Budget)?;
    if let Some(earlier) = matching {
        for score in &earlier.scores {
            work.check()?;
            if scores.len() == room {
                break;
            }
            if judged.binary_search(&named(&score.reference)).is_err() {
                scores.push(score.clone());
            }
        }
    }
    for score in &new.scores {
        work.check()?;
        scores.push(score.clone());
    }
    Ok(Pushback {
        service: new.service,
        model: new.model.clone(),
        scorer: new.scorer.clone(),
        threshold: new.threshold,
        input_tokens: tokens,
        scores,
        skipped: new.skipped,
    })
}
