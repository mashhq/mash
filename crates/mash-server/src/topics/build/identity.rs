//! Which topics of a rebuild keep an earlier topic's id, new ids for the
//! rest, and the levels written out as rows.
use super::Node;
use mash_history::history::TopicRow;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The id of each new topic: an earlier topic's when the new one holds at
/// least half of it and is at least half made of it, best matches first and
/// each earlier topic once; a new id otherwise. `members` names, for each
/// new topic, the earlier topic each of its members was in; `held` is how
/// many of the current members each earlier topic held.
pub(crate) fn stable(
    members: &[Vec<Option<&str>>],
    held: &HashMap<&str, usize>,
    ids: &mut Ids,
    level: usize,
) -> Vec<String> {
    let mut candidates: Vec<(usize, usize, &str)> = Vec::new();
    for (index, before) in members.iter().enumerate() {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for topic in before.iter().flatten() {
            *counts.entry(topic).or_default() += 1;
        }
        for (topic, shared) in counts {
            let earlier = held.get(topic).copied().unwrap_or(0);
            if shared * 2 >= before.len() && shared * 2 >= earlier {
                candidates.push((shared, index, topic));
            }
        }
    }
    choose(candidates, members.len(), ids, level)
}

/// The same mutual half-overlap matching for explicitly source-qualified
/// sets, including annotation-to-dialogue transition where one chat may
/// overlap several earlier topics. Counts are (new index, earlier ID,
/// shared members, new member count, earlier member count).
pub(crate) fn overlap_ids<'a>(
    overlaps: impl IntoIterator<Item = (usize, &'a str, usize, usize, usize)>,
    count: usize,
    ids: &mut Ids,
    level: usize,
) -> Vec<String> {
    let candidates = overlaps
        .into_iter()
        .filter_map(|(index, id, shared, new, old)| {
            (shared > 0 && shared * 2 >= new && shared * 2 >= old).then_some((shared, index, id))
        })
        .collect();
    choose(candidates, count, ids, level)
}

fn choose(
    mut candidates: Vec<(usize, usize, &str)>,
    count: usize,
    ids: &mut Ids,
    level: usize,
) -> Vec<String> {
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(b.2)));
    let mut chosen: Vec<Option<String>> = vec![None; count];
    let mut used = HashSet::new();
    for (_, index, topic) in candidates {
        if chosen[index].is_none() && used.insert(topic) {
            chosen[index] = Some(topic.to_owned());
        }
    }
    chosen
        .into_iter()
        .map(|id| id.unwrap_or_else(|| ids.fresh(level)))
        .collect()
}

/// New topic ids: unique within a build, and never an earlier topic's.
pub(crate) struct Ids {
    hasher: blake3::Hasher,
    made: u64,
    taken: HashSet<String>,
}

impl Ids {
    pub(crate) fn new(kind: &str, group: &str, now: i64, previous: &[TopicRow]) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(format!("{kind}\0{group}\0{now}\0").as_bytes());
        Self {
            hasher,
            made: 0,
            taken: previous.iter().map(|topic| topic.id.clone()).collect(),
        }
    }

    pub(crate) fn fresh(&mut self, level: usize) -> String {
        loop {
            self.made += 1;
            let mut hasher = self.hasher.clone();
            hasher.update(format!("{level}\0{}", self.made).as_bytes());
            let id = hasher.finalize().to_hex()[..16].to_owned();
            if self.taken.insert(id.clone()) {
                return id;
            }
        }
    }
}

/// The seed a group's builds choose centres from.
pub(crate) fn seed(text: &str) -> u64 {
    let hash = blake3::hash(text.as_bytes());
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&hash.as_bytes()[..8]);
    u64::from_le_bytes(bytes)
}

/// The levels as rows, each topic with its parent: the first topic above it
/// that is not a member carried up, which has its own row below.
pub(super) fn rows(levels: &[Vec<Node>], now: i64) -> Vec<TopicRow> {
    let mut up: HashMap<(usize, usize), usize> = HashMap::new();
    for (depth, level) in levels.iter().enumerate().skip(1) {
        for (index, node) in level.iter().enumerate() {
            for child in &node.children {
                up.insert((depth - 1, *child), index);
            }
        }
    }
    let parent = |mut depth: usize, mut index: usize| -> Option<String> {
        loop {
            index = *up.get(&(depth, index))?;
            depth += 1;
            let node = &levels[depth][index];
            if !node.carried {
                return Some(node.id.clone());
            }
        }
    };
    let mut rows = Vec::new();
    for (depth, level) in levels.iter().enumerate() {
        for (index, node) in level.iter().enumerate() {
            if node.carried {
                continue;
            }
            rows.push(TopicRow {
                id: node.id.clone(),
                level: i16::try_from(depth).unwrap_or(i16::MAX),
                parent_id: parent(depth, index),
                title: node.name.as_ref().map(|name| name.title.clone()),
                description: node.name.as_ref().map(|name| name.description.clone()),
                centroid: node.centroid.clone(),
                named_from: if node.name.is_some() {
                    node.named_from.iter().cloned().collect()
                } else {
                    Vec::new()
                },
                written_at: now,
            });
        }
    }
    rows
}
