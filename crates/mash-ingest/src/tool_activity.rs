//! Pair canonical tool observations without crossing branches or counting duplicates.
use crate::AppError;
use ancestry::Ancestry;
use std::collections::{HashMap, HashSet};

mod ancestry;
#[cfg(test)]
mod tests;
mod turns;
mod types;
pub use types::{DurationStatus, PairingStatus, ToolCall};

const MAX_ROWS: usize = 2_000_000;

pub struct Entry {
    pub id: String,
    pub chat_id: String,
    pub turn_id: Option<String>,
    pub ordinal: i64,
    pub parent: Option<String>,
    /// The message's recorded time in epoch milliseconds.
    pub created_at: Option<i64>,
    pub activity: crate::tools::Activity,
    pub kind: Option<String>,
    /// The tool a result-only provider item names, where the provider records
    /// it on the result rather than on a call.
    pub result_name: Option<String>,
}

#[derive(Clone, Copy)]
struct Endpoint {
    entry: usize,
    item: usize,
}

#[derive(Default)]
struct Group {
    calls: Vec<usize>,
    results: Vec<usize>,
}

#[expect(
    clippy::implicit_hasher,
    reason = "internal canonical pairing uses the same standard hash sets as its callers"
)]
pub fn rows(
    source: &str,
    entries: &[Entry],
    tree_chats: &HashSet<String>,
) -> Result<Vec<ToolCall>, AppError> {
    let ancestry = Ancestry::new(entries, tree_chats)?;
    let turns = turns::enclosing(entries);
    let mut groups = HashMap::<(&str, &str), Group>::new();
    let mut calls = Vec::new();
    let mut results = Vec::new();
    for (entry, value) in entries.iter().enumerate() {
        for (item, call) in value.activity.tool_calls.iter().enumerate() {
            if let Some(id) = &call.call_id {
                groups
                    .entry((&value.chat_id, id))
                    .or_default()
                    .calls
                    .push(calls.len());
            }
            calls.push(Endpoint { entry, item });
        }
        for (item, result) in value.activity.tool_results.iter().enumerate() {
            if let Some(id) = &result.call_id {
                groups
                    .entry((&value.chat_id, id))
                    .or_default()
                    .results
                    .push(results.len());
            }
            results.push(Endpoint { entry, item });
        }
        if calls.len() + results.len() > MAX_ROWS {
            return Err(AppError::usage(
                "canonical tool activity exceeds the per-chat row limit",
            ));
        }
    }
    let mut paired = vec![None; calls.len()];
    let mut used = vec![false; results.len()];
    let mut ambiguous_calls = vec![false; calls.len()];
    let mut ambiguous_results = vec![false; results.len()];
    for group in groups.values() {
        pair(
            group,
            entries,
            &ancestry,
            &calls,
            &results,
            &mut paired,
            &mut used,
            &mut ambiguous_calls,
            &mut ambiguous_results,
        );
    }
    let mut output = Vec::with_capacity(calls.len() + results.len());
    for (index, call) in calls.iter().enumerate() {
        let result = paired[index].map(|index| results[index]);
        let status = if ambiguous_calls[index] {
            PairingStatus::Ambiguous
        } else if result.is_some() {
            PairingStatus::Paired
        } else {
            PairingStatus::CallOnly
        };
        output.push(row(source, entries, &turns, Some(*call), result, status));
    }
    for (index, result) in results
        .iter()
        .enumerate()
        .filter(|(index, _)| !used[*index])
    {
        let status = if ambiguous_results[index] {
            PairingStatus::Ambiguous
        } else {
            PairingStatus::ResultOnly
        };
        output.push(row(source, entries, &turns, None, Some(*result), status));
    }
    output.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(output)
}

#[expect(
    clippy::too_many_arguments,
    reason = "parallel endpoint indices keep pairing linear in retained observations"
)]
fn pair(
    group: &Group,
    entries: &[Entry],
    ancestry: &Ancestry,
    calls: &[Endpoint],
    results: &[Endpoint],
    paired: &mut [Option<usize>],
    used: &mut [bool],
    ambiguous_calls: &mut [bool],
    ambiguous_results: &mut [bool],
) {
    // Reused IDs can otherwise make adversarial canonical data quadratic.
    if group.calls.len().saturating_mul(group.results.len()) > 1_000_000 {
        for call in &group.calls {
            ambiguous_calls[*call] = true;
        }
        for result in &group.results {
            ambiguous_results[*result] = true;
        }
        return;
    }
    let mut candidates = Vec::new();
    let mut call_counts = HashMap::<usize, usize>::new();
    let mut result_counts = HashMap::<usize, usize>::new();
    for call in &group.calls {
        for result in &group.results {
            let relation = ancestry.relation(entries, calls[*call].entry, results[*result].entry);
            if relation != ancestry::Relation::Unrelated {
                candidates.push((*call, *result, relation));
                *call_counts.entry(*call).or_default() += 1;
                *result_counts.entry(*result).or_default() += 1;
            }
        }
    }
    for (call, result, relation) in candidates {
        if relation == ancestry::Relation::Ancestor
            && call_counts[&call] == 1
            && result_counts[&result] == 1
        {
            paired[call] = Some(result);
            used[result] = true;
        } else {
            ambiguous_calls[call] = true;
            ambiguous_results[result] = true;
        }
    }
}

fn row(
    source: &str,
    entries: &[Entry],
    turns: &[Option<usize>],
    call: Option<Endpoint>,
    result: Option<Endpoint>,
    pairing_status: PairingStatus,
) -> ToolCall {
    let endpoint = call.or(result).expect("each tool row has an endpoint");
    let entry = &entries[endpoint.entry];
    let called = call.map(|endpoint| &entries[endpoint.entry].activity.tool_calls[endpoint.item]);
    let returned =
        result.map(|endpoint| &entries[endpoint.entry].activity.tool_results[endpoint.item]);
    let mut row = ToolCall {
        source_id: source.into(),
        id: format!(
            "{}:{}:{}",
            entry.id,
            if call.is_some() { "call" } else { "result" },
            endpoint.item
        ),
        chat_id: entry.chat_id.clone(),
        turn_id: turns[endpoint.entry].and_then(|member| entries[member].turn_id.clone()),
        call_id: called
            .and_then(|call| call.call_id.clone())
            .or_else(|| returned.and_then(|result| result.call_id.clone())),
        tool_name: called
            .and_then(|call| call.name.clone())
            .or_else(|| result.and_then(|endpoint| entries[endpoint.entry].result_name.clone())),
        tool_kind: call.and_then(|endpoint| entries[endpoint.entry].kind.clone()),
        call_message_id: call.map(|endpoint| entries[endpoint.entry].id.clone()),
        result_message_id: result.map(|endpoint| entries[endpoint.entry].id.clone()),
        status: None,
        duration_ms: None,
        started_at: None,
        completed_at: None,
        duration_source: None,
        duration_message_id: None,
        pairing_status,
        duration_status: DurationStatus::Missing,
        call_execution: called.and_then(|call| call.execution.clone()),
        result_execution: returned.and_then(|result| result.execution.clone()),
    };
    row.measure();
    // One provider item carrying both endpoints has no interval between them.
    let returned_at = result
        .filter(|result| call.is_some_and(|call| call.entry != result.entry))
        .and_then(|result| entries[result.entry].created_at);
    row.estimate(
        call.and_then(|call| entries[call.entry].created_at),
        returned_at,
    );
    row
}
