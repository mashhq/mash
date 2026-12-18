//! The sample rotates repositories and opening/middle/late prompt positions.
use super::{Core, PeriodHistory, Result, Started, Work, substantive};
use crate::insights::{
    analysis::topics::Error,
    reflection::{
        history::{ChatKey, Dialogue, Prompt},
        lineage::Lineage,
    },
};
use std::collections::{BTreeMap, VecDeque};

pub(super) fn alternate<'a>(
    history: &PeriodHistory<'a>,
    core: &Core<'a>,
    work: &Work<'_>,
) -> Result<Vec<ChatKey<'a>>> {
    let mut groups: Vec<Vec<ChatKey<'a>>> = Vec::new();
    let mut positions = BTreeMap::new();
    for &key in &core.listed {
        work.check()?;
        if history.chats[&key].started == Started::Headless {
            continue;
        }
        let name = core.repositories[&key].as_deref();
        let index = *positions.entry(name).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[index].push(key);
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(core.listed.len())
        .map_err(|_| Error::Budget)?;
    let mut depth = 0;
    loop {
        let before = output.len();
        for group in &groups {
            work.check()?;
            if let Some(key) = group.get(depth) {
                output.push(*key);
            }
        }
        if output.len() == before {
            return Ok(output);
        }
        depth += 1;
    }
}

pub(super) fn picks<'a, 'h>(
    prompts: &[&'h Prompt<'a>],
    lineage: &Lineage<'_>,
    offset: usize,
    work: &Work<'_>,
) -> Result<Vec<&'h Dialogue<'a>>> {
    let mut ordered = BTreeMap::new();
    for (index, prompt) in prompts.iter().enumerate() {
        work.check()?;
        ordered.insert((prompt.message.row.ordinal, index), *prompt);
    }
    let count = ordered.len();
    let mut eligible = Vec::new();
    eligible
        .try_reserve_exact(count)
        .map_err(|_| Error::Budget)?;
    for (position, prompt) in ordered.into_values().enumerate() {
        work.check()?;
        if !lineage.is_copy(prompt.message.row) && substantive(&prompt.text, work)? {
            eligible.push((position, &prompt.message));
        }
    }
    if eligible.is_empty() {
        return Ok(Vec::new());
    }
    let targets = [0, (count - 1) / 2, count - 1];
    let mut chosen = Vec::new();
    chosen
        .try_reserve_exact(eligible.len())
        .map_err(|_| Error::Budget)?;
    for step in 0..3 {
        let target = targets[(offset + step) % 3];
        let mut best = None;
        for (index, (position, _)) in eligible.iter().enumerate() {
            work.check()?;
            if chosen.contains(&index) {
                continue;
            }
            let candidate = (position.abs_diff(target), index);
            if best.is_none_or(|previous| candidate < previous) {
                best = Some(candidate);
            }
        }
        if let Some((_, index)) = best {
            chosen.push(index);
        }
    }
    for index in spread(eligible.len(), work)? {
        work.check()?;
        // Only the three rotating targets have already been selected.
        if !chosen[..chosen.len().min(3)].contains(&index) {
            chosen.push(index);
        }
    }
    let mut output = Vec::new();
    output
        .try_reserve_exact(chosen.len())
        .map_err(|_| Error::Budget)?;
    for index in chosen {
        work.check()?;
        output.push(eligible[index].1);
    }
    Ok(output)
}

pub(super) fn spread(count: usize, work: &Work<'_>) -> Result<Vec<usize>> {
    let mut intervals = VecDeque::new();
    intervals
        .try_reserve(count.saturating_add(1))
        .map_err(|_| Error::Budget)?;
    intervals.push_back((0, count));
    let mut output = Vec::new();
    output.try_reserve_exact(count).map_err(|_| Error::Budget)?;
    while let Some((low, high)) = intervals.pop_front() {
        work.check()?;
        if low >= high {
            continue;
        }
        let middle = low + (high - low) / 2;
        output.push(middle);
        intervals.push_back((low, middle));
        intervals.push_back((middle + 1, high));
    }
    Ok(output)
}
