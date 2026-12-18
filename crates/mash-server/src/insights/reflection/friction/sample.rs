//! Highest scores first, stable source/chat/ordinal ties, spread over chats.
use super::{Candidate, Result, Work, candidates::prefix};
use mash_protocol::insights::reflection::FrictionPrompt;
use std::{cmp::Reverse, collections::BTreeMap};

pub(super) fn sampled(
    flagged: &[(f64, &Candidate<'_, '_>)],
    work: &Work<'_>,
) -> Result<Vec<FrictionPrompt>> {
    let mut ordered = BTreeMap::new();
    for (index, (score, candidate)) in flagged.iter().enumerate() {
        work.check()?;
        let row = candidate.prompt.message.row;
        // All scores were validated finite [0,1]. Positive IEEE bits have
        // numeric order; signed zero compares equal, as in Python's stable sort.
        let magnitude = if *score == 0.0 { 0 } else { score.to_bits() };
        ordered.insert(
            (
                Reverse(magnitude),
                row.source_id.as_str(),
                row.chat_id.as_str(),
                row.ordinal,
                index,
            ),
            (*score, *candidate),
        );
    }
    let mut taken = BTreeMap::new();
    let mut chosen = Vec::new();
    chosen
        .try_reserve_exact(flagged.len().min(20))
        .map_err(|_| super::super::topics::Error::Budget)?;
    for (score, candidate) in ordered.into_values() {
        work.check()?;
        let row = candidate.prompt.message.row;
        let key = (row.source_id.as_str(), row.chat_id.as_str());
        let count = taken.entry(key).or_insert(0);
        if *count >= 3 {
            continue;
        }
        *count += 1;
        let content = candidate.prompt.message.content;
        let text = prefix(content, 300);
        chosen.push(FrictionPrompt {
            reference: candidate.reference(),
            score,
            text: text.to_owned(),
            truncated: text.len() < content.len(),
        });
        if chosen.len() == 20 {
            break;
        }
    }
    Ok(chosen)
}
