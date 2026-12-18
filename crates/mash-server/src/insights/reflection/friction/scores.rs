//! A score stands only while its exact source-qualified candidate input stands.
use super::super::history::ChatKey;
use super::{Found, Result, Work, bounds, sample};
use mash_protocol::insights::reflection::{FrictionFacts, PromptScore, Pushback, SignalCount};
use std::collections::BTreeMap;

pub(in super::super) fn standing(
    found: &Found<'_, '_>,
    scores: &Pushback,
    work: &Work<'_>,
) -> Result<Vec<PromptScore>> {
    bounds::admit(found, scores, work)?;
    let mut by_ref = BTreeMap::new();
    for score in &scores.scores {
        work.check()?;
        let reference = &score.reference;
        by_ref.insert(
            (
                reference.source_id.as_str(),
                reference.chat_id.as_str(),
                reference.message_id.as_str(),
            ),
            score,
        );
    }
    let mut kept = Vec::new();
    kept.try_reserve_exact(found.items.len())
        .map_err(|_| super::super::topics::Error::Budget)?;
    for candidate in &found.items {
        work.check()?;
        let row = candidate.prompt.message.row;
        let Some(score) = by_ref.get(&(
            row.source_id.as_str(),
            row.chat_id.as_str(),
            row.id.as_str(),
        )) else {
            continue;
        };
        if score
            .input
            .as_deref()
            .is_none_or(|input| input == candidate.input)
        {
            kept.push(PromptScore {
                reference: candidate.reference(),
                score: score.score,
                input: Some(candidate.input.clone()),
            });
        }
    }
    Ok(kept)
}

pub(in super::super) fn pushback<'d>(
    found: &Found<'_, 'd>,
    scores: &Pushback,
    work: &Work<'_>,
) -> Result<(FrictionFacts, BTreeMap<ChatKey<'d>, usize>)> {
    bounds::admit(found, scores, work)?;
    let standing = standing(found, scores, work)?;
    let mut by_ref = BTreeMap::new();
    for score in &standing {
        work.check()?;
        let reference = &score.reference;
        by_ref.insert(
            (
                reference.source_id.as_str(),
                reference.chat_id.as_str(),
                reference.message_id.as_str(),
            ),
            score.score,
        );
    }
    let mut per_chat = BTreeMap::new();
    let mut flagged = Vec::new();
    flagged
        .try_reserve_exact(found.items.len())
        .map_err(|_| super::super::topics::Error::Budget)?;
    let mut measured = 0;
    for candidate in &found.items {
        work.check()?;
        let row = candidate.prompt.message.row;
        let key = (
            row.source_id.as_str(),
            row.chat_id.as_str(),
            row.id.as_str(),
        );
        let Some(score) = by_ref.get(&key) else {
            continue;
        };
        measured += 1;
        if *score >= scores.threshold {
            flagged.push((*score, candidate));
            *per_chat.entry((key.0, key.1)).or_insert(0) += 1;
        }
    }
    let facts = FrictionFacts {
        service: scores.service,
        model: scores.model.clone(),
        scorer: scores.scorer.clone(),
        threshold: scores.threshold,
        prompts_scored: measured,
        input_tokens: scores.input_tokens,
        pushback: SignalCount {
            prompts: flagged.len() as u64,
            chats: per_chat.len() as u64,
        },
        sample: sample::sampled(&flagged, work)?,
    };
    Ok((facts, per_chat))
}
