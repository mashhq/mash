//! Bounded forest intervals for branch-aware tool pairing.
use super::{AppError, tool_rows::Entry};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Relation {
    Ancestor,
    Unrelated,
    Unknown,
}

pub(super) struct Ancestry {
    intervals: Vec<(usize, usize)>,
    incomplete: Vec<bool>,
    tree_chats: HashSet<String>,
}

impl Ancestry {
    pub fn new(entries: &[Entry], tree_chats: &HashSet<String>) -> Result<Self, AppError> {
        let ids: HashMap<_, _> = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.id.as_str(), index))
            .collect();
        let mut children = vec![Vec::new(); entries.len()];
        let mut roots = Vec::new();
        let mut incomplete = vec![false; entries.len()];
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
                incomplete[index] = entry
                    .parent
                    .as_ref()
                    .is_some_and(|parent| !parent.is_empty());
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
                for child in &children[index] {
                    incomplete[*child] = incomplete[index];
                    stack.push((*child, false));
                }
            }
        }
        if visited != entries.len() {
            return Err(AppError::database_data(
                "analytics message ancestry contains a cycle",
            ));
        }
        Ok(Self {
            intervals,
            incomplete,
            tree_chats: tree_chats.clone(),
        })
    }

    pub fn relation(&self, entries: &[Entry], call: usize, result: usize) -> Relation {
        if call == result {
            return Relation::Ancestor;
        }
        let left = &entries[call];
        let right = &entries[result];
        if !self.tree_chats.contains(&left.chat_id) && left.ordinal < right.ordinal {
            return Relation::Ancestor;
        }
        let (start, end) = self.intervals[call];
        let (other, _) = self.intervals[result];
        if start < other && other < end {
            Relation::Ancestor
        } else if self.incomplete[result] {
            Relation::Unknown
        } else {
            Relation::Unrelated
        }
    }
}
