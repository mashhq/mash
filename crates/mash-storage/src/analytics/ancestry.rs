//! Bounded forest intervals for branch-aware tool pairing.
use super::{AppError, tool_rows::Entry};
use std::collections::HashMap;

pub(super) struct Ancestry {
    intervals: Vec<(usize, usize)>,
}

impl Ancestry {
    pub fn new(entries: &[Entry]) -> Result<Self, AppError> {
        let ids: HashMap<_, _> = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.id.as_str(), index))
            .collect();
        let mut children = vec![Vec::new(); entries.len()];
        let mut roots = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            if let Some(parent) = entry.parent.as_deref().and_then(|id| ids.get(id)) {
                if entries[*parent].chat_id != entry.chat_id {
                    return Err(AppError::database_data(
                        "analytics message ancestry crosses chats",
                    ));
                }
                children[*parent].push(index);
            } else {
                roots.push(index);
            }
        }
        let mut intervals = vec![(0, 0); entries.len()];
        let mut clock = 0;
        let mut visited = 0;
        let mut stack: Vec<_> = roots.into_iter().map(|root| (root, false)).collect();
        while let Some((index, leaving)) = stack.pop() {
            clock += 1;
            if leaving {
                intervals[index].1 = clock;
            } else {
                visited += 1;
                intervals[index].0 = clock;
                stack.push((index, true));
                stack.extend(children[index].iter().map(|child| (*child, false)));
            }
        }
        if visited != entries.len() {
            return Err(AppError::database_data(
                "analytics message ancestry contains a cycle",
            ));
        }
        Ok(Self { intervals })
    }

    pub fn precedes(&self, entries: &[Entry], call: usize, result: usize) -> bool {
        if call == result {
            return true;
        }
        let left = &entries[call];
        let right = &entries[result];
        if left.parent.is_none() && right.parent.is_none() {
            return left.ordinal < right.ordinal;
        }
        let (start, end) = self.intervals[call];
        let (other, _) = self.intervals[result];
        start < other && other < end
    }
}
