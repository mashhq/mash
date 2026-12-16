//! The turn a tool observation happened in, for messages that are in no turn.
use super::Entry;
use std::collections::HashMap;

/// For each entry, the entry whose turn it belongs to: itself when it is a
/// turn member, otherwise its nearest ancestor that is one. Tool calls and
/// results rarely carry dialogue, so they are seldom turn members themselves.
/// A message without a recorded parent follows the previous message of its
/// chat, as it does when turns are derived; an explicit root has no ancestor.
pub(super) fn enclosing(entries: &[Entry]) -> Vec<Option<usize>> {
    let ids: HashMap<_, _> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| ((entry.chat_id.as_str(), entry.id.as_str()), index))
        .collect();
    let mut order: Vec<_> = (0..entries.len()).collect();
    order.sort_by_key(|index| entries[*index].ordinal);
    let mut resolved = vec![None; entries.len()];
    let mut visited = vec![false; entries.len()];
    let mut previous = HashMap::<&str, usize>::new();
    for index in order {
        let entry = &entries[index];
        let parent = match entry.parent.as_deref() {
            None => previous.get(entry.chat_id.as_str()).copied(),
            Some(parent) => ids.get(&(entry.chat_id.as_str(), parent)).copied(),
        };
        resolved[index] = if entry.turn_id.is_some() {
            Some(index)
        } else {
            // A parent that does not precede its child has not been visited.
            parent
                .filter(|parent| visited[*parent])
                .and_then(|parent| resolved[parent])
        };
        visited[index] = true;
        previous.insert(&entry.chat_id, index);
    }
    resolved
}
