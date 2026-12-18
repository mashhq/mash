//! Keyless hierarchy over canonical turns, using the existing spherical policy.
use super::{build, cluster, keywords};
use build::identity::{Ids, overlap_ids, seed};
use mash_history::history::{
    DialogueMember, DialogueSnapshot, MappingDisposition, TopicMapping, TopicRow,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
mod upper;

type Key = (String, String, String);

pub(crate) struct Built {
    pub(crate) topics: Vec<TopicRow>,
    pub(crate) members: Vec<DialogueMember>,
    pub(crate) mappings: Vec<TopicMapping>,
}

struct Node {
    id: String,
    members: Vec<usize>,
    centroid: Vec<f32>,
    row: usize,
}

fn key(snapshot: &DialogueSnapshot, index: usize, transition: bool) -> Key {
    let input = &snapshot.inputs[index];
    (
        input.node_id.clone(),
        input.chat_id.clone(),
        if transition {
            String::new()
        } else {
            input.turn_id.clone()
        },
    )
}

/// Old base membership is lifted through the stored parent edges. The
/// transition compares distinct chats; subsequent runs compare actual turns.
fn previous(snapshot: &DialogueSnapshot, transition: bool) -> BTreeMap<String, BTreeSet<Key>> {
    let parents: HashMap<&str, Option<&str>> = snapshot
        .topics
        .iter()
        .map(|topic| (topic.id.as_str(), topic.parent_id.as_deref()))
        .collect();
    let mut result = BTreeMap::<String, BTreeSet<Key>>::new();
    let members: Vec<(Key, &str)> = if transition {
        snapshot
            .previous_chats
            .iter()
            .map(|(node, chat, id)| ((node.clone(), chat.clone(), String::new()), id.as_str()))
            .collect()
    } else {
        snapshot
            .previous_members
            .iter()
            .map(|(node, chat, turn, id)| ((node.clone(), chat.clone(), turn.clone()), id.as_str()))
            .collect()
    };
    for (key, id) in members {
        let mut current = Some(id);
        // The schema admits at most three levels. A corrupt cycle cannot
        // turn a read or a build into an unbounded walk.
        for _ in 0..3 {
            let Some(id) = current else {
                break;
            };
            result.entry(id.into()).or_default().insert(key.clone());
            current = parents.get(id).copied().flatten();
        }
    }
    result
}

fn identify(
    snapshot: &DialogueSnapshot,
    groups: &[Vec<usize>],
    old: &BTreeMap<String, BTreeSet<Key>>,
    ids: &mut Ids,
    depth: usize,
    transition: bool,
) -> Vec<String> {
    let old: BTreeMap<&str, &BTreeSet<Key>> = snapshot
        .topics
        .iter()
        .filter(|topic| usize::try_from(topic.level).ok() == Some(depth))
        .filter_map(|topic| {
            old.get(&topic.id)
                .map(|members| (topic.id.as_str(), members))
        })
        .collect();
    let keys: Vec<BTreeSet<Key>> = groups
        .iter()
        .map(|members| {
            members
                .iter()
                .map(|index| key(snapshot, *index, transition))
                .collect()
        })
        .collect();
    let overlaps = keys.iter().enumerate().flat_map(|(index, members)| {
        old.iter().map(move |(id, before)| {
            (
                index,
                *id,
                members.intersection(before).count(),
                members.len(),
                before.len(),
            )
        })
    });
    overlap_ids(overlaps, keys.len(), ids, depth)
}

fn check(cancel: &AtomicBool) -> Result<(), build::Halt> {
    if cancel.load(Ordering::Relaxed) {
        Err(build::Halt("dialogue topic build was superseded".into()))
    } else {
        Ok(())
    }
}

pub(crate) fn build(
    group: &str,
    snapshot: DialogueSnapshot,
    now: i64,
    cancel: &AtomicBool,
) -> Result<Built, build::Halt> {
    check(cancel)?;
    let groups = base_groups(group, &snapshot, cancel)?;
    #[cfg(all(test, feature = "test-support"))]
    super::maintenance::calibration::stage("clustering_end");
    let mut ids = Ids::new("dialogue-topic", group, now, &snapshot.topics);
    let transition = snapshot.previous_members.is_empty() && snapshot.certificate.generation == 0;
    let old = previous(&snapshot, transition);
    let assigned = identify(&snapshot, &groups.members, &old, &mut ids, 0, transition);
    let terms: Vec<Vec<String>> = snapshot
        .inputs
        .iter()
        .map(|input| keywords::terms(&input.text))
        .collect();
    #[cfg(all(test, feature = "test-support"))]
    super::maintenance::calibration::stage("terms_end");
    let mut topics = Vec::<TopicRow>::new();
    let mut nodes = Vec::<Node>::new();
    for ((id, members), centroid) in assigned.into_iter().zip(groups.members).zip(groups.centres) {
        let row = topics.len();
        topics.push(row_of(&snapshot, &id, &members, centroid.clone(), 0, now));
        nodes.push(Node {
            id,
            members,
            centroid,
            row,
        });
    }
    let mut placements = vec![None; snapshot.inputs.len()];
    for node in &nodes {
        for index in &node.members {
            placements[*index] = Some((
                node.id.clone(),
                cluster::dot(&snapshot.inputs[*index].vector, &node.centroid),
            ));
        }
    }
    upper::Hierarchy {
        group,
        snapshot: &snapshot,
        old: &old,
        ids: &mut ids,
        transition,
        now,
        cancel,
    }
    .extend(nodes, &mut topics)?;
    #[cfg(all(test, feature = "test-support"))]
    super::maintenance::calibration::stage("upper_end");
    let documents: Vec<Vec<String>> = topics
        .iter()
        .map(|topic| {
            members_of(&topics, &placements, &topic.id)
                .into_iter()
                .flat_map(|index| terms[index].iter().cloned())
                .collect()
        })
        .collect();
    for (topic, label) in topics.iter_mut().zip(keywords::labels(&documents)) {
        topic.description = Some(format!("Dialogue about {label}."));
        topic.title = Some(label);
    }
    let mappings = mappings(&snapshot, &topics, &placements, &old, transition);
    #[cfg(all(test, feature = "test-support"))]
    super::maintenance::calibration::stage("labels_and_mappings_end");
    let members = snapshot
        .inputs
        .into_iter()
        .zip(placements)
        .zip(terms)
        .map(|((mut input, placement), terms)| {
            input.text.clear();
            let (topic_id, similarity) = placement.map_or((None, None), |(id, similarity)| {
                (Some(id), Some(similarity))
            });
            DialogueMember {
                input,
                topic_id,
                similarity,
                terms,
            }
        })
        .collect();
    check(cancel)?;
    Ok(Built {
        topics,
        members,
        mappings,
    })
}

fn base_groups(
    group: &str,
    snapshot: &DialogueSnapshot,
    cancel: &AtomicBool,
) -> Result<cluster::Groups, build::Halt> {
    let dimensions = snapshot
        .inputs
        .first()
        .map_or(0, |input| input.vector.len());
    if snapshot.inputs.iter().any(|input| {
        input.vector.is_empty()
            || input.vector.len() != dimensions
            || input.vector.iter().any(|value| !value.is_finite())
    }) {
        return Err(build::Halt(
            "dialogue embeddings are missing or incompatible".into(),
        ));
    }
    let points: Vec<&[f32]> = snapshot
        .inputs
        .iter()
        .map(|input| input.vector.as_slice())
        .collect();
    let seeds: Vec<Vec<f32>> = snapshot
        .topics
        .iter()
        .filter(|topic| topic.level == 0 && topic.centroid.len() == dimensions)
        .map(|topic| topic.centroid.clone())
        .collect();
    let groups = cluster::kmeans(
        &points,
        points.len().div_ceil(build::BASE_SIZE),
        &seeds,
        seed(group),
    );
    check(cancel)?;
    let groups = cluster::cohere(&points, groups, build::COHESION, seed(group));
    check(cancel)?;
    let groups = cluster::split(&points, groups, build::SPLIT, seed(group));
    let chats: Vec<String> = snapshot
        .inputs
        .iter()
        .map(|input| mash_history::history::chat_key(&input.node_id, &input.chat_id))
        .collect();
    let sources: Vec<&str> = chats.iter().map(String::as_str).collect();
    let (groups, _) = cluster::trimmed(&points, groups, build::OUTLIER, &sources);
    check(cancel)?;
    Ok(groups)
}

fn row_of(
    snapshot: &DialogueSnapshot,
    id: &str,
    members: &[usize],
    centroid: Vec<f32>,
    depth: usize,
    now: i64,
) -> TopicRow {
    TopicRow {
        id: id.into(),
        level: i16::try_from(depth).unwrap_or(2),
        parent_id: None,
        title: None,
        description: None,
        centroid,
        named_from: keywords::sources(members.iter().map(|index| {
            let input = &snapshot.inputs[*index];
            (input.node_id.as_str(), input.chat_id.as_str())
        })),
        written_at: now,
    }
}

fn members_of(topics: &[TopicRow], placements: &[Option<(String, f32)>], id: &str) -> Vec<usize> {
    let parents: HashMap<&str, Option<&str>> = topics
        .iter()
        .map(|topic| (topic.id.as_str(), topic.parent_id.as_deref()))
        .collect();
    placements
        .iter()
        .enumerate()
        .filter_map(|(index, placement)| {
            let mut current = placement.as_ref().map(|(id, _)| id.as_str());
            for _ in 0..3 {
                let Some(topic) = current else {
                    break;
                };
                if topic == id {
                    return Some(index);
                }
                current = parents.get(topic).copied().flatten();
            }
            None
        })
        .collect()
}

fn mappings(
    snapshot: &DialogueSnapshot,
    topics: &[TopicRow],
    placements: &[Option<(String, f32)>],
    old: &BTreeMap<String, BTreeSet<Key>>,
    transition: bool,
) -> Vec<TopicMapping> {
    let new: Vec<(&TopicRow, BTreeSet<Key>)> = topics
        .iter()
        .map(|topic| {
            (
                topic,
                members_of(topics, placements, &topic.id)
                    .into_iter()
                    .map(|index| key(snapshot, index, transition))
                    .collect(),
            )
        })
        .collect();
    let mut result = Vec::new();
    for before in &snapshot.topics {
        let Some(members) = old.get(&before.id) else {
            result.push(TopicMapping {
                previous: before.id.clone(),
                current: None,
                disposition: MappingDisposition::Unresolved,
            });
            continue;
        };
        let matches: Vec<_> = new
            .iter()
            .filter(|(topic, keys)| topic.level == before.level && !members.is_disjoint(keys))
            .collect();
        if matches.is_empty() {
            result.push(TopicMapping {
                previous: before.id.clone(),
                current: None,
                disposition: MappingDisposition::Unresolved,
            });
        }
        for (topic, keys) in &matches {
            let overlap = members.intersection(keys).count();
            let ties = matches
                .iter()
                .filter(|(_, other)| members.intersection(other).count() == overlap)
                .count()
                > 1;
            let merged = old
                .iter()
                .filter(|(id, other)| {
                    *id != &before.id
                        && !other.is_disjoint(keys)
                        && snapshot
                            .topics
                            .iter()
                            .any(|t| t.id == **id && t.level == topic.level)
                })
                .count()
                > 0;
            let disposition = if ties {
                MappingDisposition::Ambiguous
            } else if members == keys {
                MappingDisposition::Exact
            } else if matches.len() > 1 {
                MappingDisposition::Split
            } else if merged {
                MappingDisposition::Merged
            } else {
                MappingDisposition::Retained
            };
            result.push(TopicMapping {
                previous: before.id.clone(),
                current: Some(topic.id.clone()),
                disposition,
            });
        }
    }
    result
}

#[cfg(test)]
mod tests;
