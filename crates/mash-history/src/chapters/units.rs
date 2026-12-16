//! The units chapters divide: the person's turns, or the agent's messages.
use super::{Message, quotes};
use crate::role::Role;

/// What the rules need of one unit.
#[derive(Clone, Debug)]
pub(super) struct Unit {
    /// Index of its first message.
    pub first: usize,
    /// When its first message was written, in milliseconds.
    pub start: Option<i64>,
    /// When the person's own turn last had activity; turns folded into it do
    /// not move this, so they cannot hide a long absence.
    pub end: Option<i64>,
    /// Its direction in the search index's space, or none when the index
    /// holds no vector for any of its messages.
    pub vector: Option<Vec<f64>>,
    /// Every request in it is a confirmation, such as "yes" or "go ahead".
    pub confirmation: bool,
    /// Its first substantive request.
    pub opening: Option<usize>,
}

/// The person's turns, with the turns nobody typed folded into the turn
/// before them. A message the turn derivation left without a turn (a tool
/// call, its result, a compaction marker) belongs to its parent's turn, or,
/// with no parent recorded or one outside the chat, to the turn of the
/// message before it.
pub(super) fn turns(messages: &[Message]) -> Vec<Unit> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut turns = std::collections::HashMap::new();
    let mut placed = std::collections::HashMap::new();
    let mut current: Option<usize> = None;
    for (index, message) in messages.iter().enumerate() {
        let place = if let Some(turn) = message.turn.as_deref() {
            *turns.entry(turn).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            })
        } else {
            let followed = message
                .parent
                .as_deref()
                .and_then(|parent| placed.get(parent))
                .copied()
                .or(current);
            followed.unwrap_or_else(|| {
                groups.push(Vec::new());
                groups.len() - 1
            })
        };
        groups[place].push(index);
        placed.insert(message.id.as_str(), place);
        current = Some(place);
    }
    groups.sort_by_key(|members| members[0]);
    let mut units: Vec<(Unit, Vec<usize>)> = Vec::new();
    for members in groups {
        let times = members
            .iter()
            .filter_map(|&index| messages[index].created_at);
        let (start, end) = (times.clone().min(), times.max());
        match units.last_mut() {
            Some((_, folded)) if !messages[members[0]].request() => folded.extend(members),
            _ => units.push((
                Unit {
                    first: members[0],
                    start,
                    end,
                    vector: None,
                    confirmation: false,
                    opening: None,
                },
                members,
            )),
        }
    }
    units
        .into_iter()
        .map(|(mut unit, members)| {
            let requests = members
                .iter()
                .copied()
                .filter(|&index| messages[index].request())
                .collect::<Vec<_>>();
            let substantive = |index: &usize| quotes::substantive(&messages[*index].text);
            unit.confirmation = !requests.is_empty() && !requests.iter().any(substantive);
            unit.opening = requests.iter().copied().find(substantive);
            let asked = mean(requests.iter().map(|&index| &messages[index].vector));
            let answered = mean(
                members
                    .iter()
                    .filter(|&&index| messages[index].role == Role::Assistant)
                    .map(|&index| &messages[index].vector),
            );
            unit.vector = match (asked, answered) {
                (Some(asked), Some(answered)) => Some(normalized(
                    asked
                        .iter()
                        .zip(&answered)
                        .map(|(a, b)| REQUEST_WEIGHT * a + (1.0 - REQUEST_WEIGHT) * b)
                        .collect(),
                )),
                (asked, answered) => asked.or(answered),
            };
            unit
        })
        .collect()
}

/// How much the person's requests weigh in a turn's vector against the
/// agent's replies.
const REQUEST_WEIGHT: f64 = 0.5;

/// The agent's dialogue messages that have a vector, one unit each.
pub(super) fn messages(messages: &[Message]) -> Vec<Unit> {
    messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.role == Role::Assistant && message.dialogue)
        .filter_map(|(index, message)| {
            Some(Unit {
                first: index,
                start: message.created_at,
                end: message.created_at,
                vector: Some(normalized(message.vector.clone()?)),
                confirmation: false,
                opening: None,
            })
        })
        .collect()
}

/// The direction of the vectors' sum, or none without any vector.
pub(super) fn mean<'a>(vectors: impl Iterator<Item = &'a Option<Vec<f64>>>) -> Option<Vec<f64>> {
    let mut sum: Option<Vec<f64>> = None;
    for vector in vectors.flatten() {
        let unit = normalized(vector.clone());
        match &mut sum {
            Some(sum) if sum.len() == unit.len() => {
                for (total, value) in sum.iter_mut().zip(unit) {
                    *total += value;
                }
            }
            Some(_) => {}
            None => sum = Some(unit),
        }
    }
    sum.map(normalized)
}

pub(super) fn normalized(mut vector: Vec<f64>) -> Vec<f64> {
    let length = vector.iter().map(|value| value * value).sum::<f64>().sqrt();
    if length > 0.0 {
        for value in &mut vector {
            *value /= length;
        }
    }
    vector
}
