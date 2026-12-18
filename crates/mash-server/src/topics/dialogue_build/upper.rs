//! Upper levels preserve descendant evidence and carry lone children.
use super::{
    AtomicBool, BTreeMap, BTreeSet, DialogueSnapshot, Ids, Key, Node, TopicRow, build, check,
    cluster, identify, row_of, seed,
};

pub(super) struct Hierarchy<'a> {
    pub(super) group: &'a str,
    pub(super) snapshot: &'a DialogueSnapshot,
    pub(super) old: &'a BTreeMap<String, BTreeSet<Key>>,
    pub(super) ids: &'a mut Ids,
    pub(super) transition: bool,
    pub(super) now: i64,
    pub(super) cancel: &'a AtomicBool,
}

impl Hierarchy<'_> {
    pub(super) fn extend(
        self,
        mut nodes: Vec<Node>,
        topics: &mut Vec<TopicRow>,
    ) -> Result<(), build::Halt> {
        for (depth, target) in build::targets(nodes.len()).into_iter().enumerate() {
            check(self.cancel)?;
            let centres: Vec<&[f32]> = nodes.iter().map(|node| node.centroid.as_slice()).collect();
            let groups =
                cluster::kmeans(&centres, target, &[], seed(self.group) ^ (depth as u64 + 1));
            let unions: Vec<Vec<usize>> = groups
                .members
                .iter()
                .map(|children| {
                    children
                        .iter()
                        .flat_map(|index| nodes[*index].members.iter().copied())
                        .collect()
                })
                .collect();
            let assigned = identify(
                self.snapshot,
                &unions,
                self.old,
                self.ids,
                depth + 1,
                self.transition,
            );
            let mut upper = Vec::new();
            for ((children, members), id) in groups.members.into_iter().zip(unions).zip(assigned) {
                if let [only] = children.as_slice() {
                    let child = &nodes[*only];
                    upper.push(Node {
                        id: child.id.clone(),
                        members: child.members.clone(),
                        centroid: child.centroid.clone(),
                        row: child.row,
                    });
                    continue;
                }
                // A child's weight is its distinct underlying dialogue
                // evidence, not one equal vote for every child centroid.
                let Some(centroid) = cluster::mean(
                    members
                        .iter()
                        .map(|index| self.snapshot.inputs[*index].vector.as_slice()),
                ) else {
                    continue;
                };
                for child in children {
                    topics[nodes[child].row].parent_id = Some(id.clone());
                }
                let row = topics.len();
                topics.push(row_of(
                    self.snapshot,
                    &id,
                    &members,
                    centroid.clone(),
                    depth + 1,
                    self.now,
                ));
                upper.push(Node {
                    id,
                    members,
                    centroid,
                    row,
                });
            }
            nodes = upper;
        }
        Ok(())
    }
}
