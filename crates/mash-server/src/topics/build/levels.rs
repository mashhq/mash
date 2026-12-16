//! The levels above the base: topics embedded by their names, split into
//! neighbourhoods, each grouped by the annotation service into broader
//! topics, and near duplicates across neighbourhoods merged.
use super::super::cluster;
use super::super::naming::{Group, Name, ToGroup};
use super::identity::{Ids, seed, stable};
use super::{COHESION, Halt, MERGE, NEIGHBOURHOOD, Node, Steps, siblings};
use mash_history::history::TopicRow;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;

/// Build the level above `below`, of about `target` topics; topics of
/// `below` the grouping names as one subject are joined first.
pub(super) async fn level<E, EF, N, G, GF>(
    below: &mut Vec<Node>,
    target: usize,
    previous: &[TopicRow],
    ids: &mut Ids,
    depth: usize,
    steps: &Steps<E, N, G>,
) -> Result<Vec<Node>, Halt>
where
    E: Fn(Vec<String>) -> EF,
    EF: Future<Output = Result<Vec<Vec<f32>>, Halt>>,
    G: Fn(Vec<ToGroup>, usize) -> GF,
    GF: Future<Output = Result<Vec<Group>, Halt>>,
{
    let vectors = name_vectors(below, steps).await?;
    let points: Vec<&[f32]> = vectors.iter().map(Vec::as_slice).collect();
    let neighbourhoods = cluster::kmeans(
        &points,
        below.len().div_ceil(NEIGHBOURHOOD),
        &[],
        seed(&below[0].id) ^ depth as u64,
    );
    // Each broader topic: its name and the indexes of its members below.
    let mut proposed: Vec<(Name, Vec<usize>)> = Vec::new();
    // Sets of topics below named as one subject.
    let mut same: Vec<Vec<usize>> = Vec::new();
    for members in &neighbourhoods.members {
        if let [only] = members.as_slice() {
            // A topic alone in its neighbourhood is carried up as it is.
            if let Some(name) = &below[*only].name {
                proposed.push((name.clone(), vec![*only]));
                continue;
            }
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a share of a small target"
        )]
        let want = ((members.len() * target) as f64 / below.len() as f64)
            .round()
            .max(1.0) as usize;
        let topics: Vec<ToGroup> = members
            .iter()
            .map(|i| {
                let node = &below[*i];
                let name = node.name.clone().unwrap_or_else(|| Name {
                    title: "Unnamed topic".into(),
                    description: "A topic whose name was not written.".into(),
                });
                ToGroup {
                    id: node.id.clone(),
                    title: name.title,
                    description: name.description,
                }
            })
            .collect();
        let index: HashMap<&str, usize> = members
            .iter()
            .map(|i| (below[*i].id.as_str(), *i))
            .collect();
        for group in (steps.group)(topics, want).await? {
            let children = group
                .members
                .iter()
                .filter_map(|id| index.get(id.as_str()).copied())
                .collect();
            proposed.push((group.name, children));
            same.extend(group.same.iter().map(|set| {
                set.iter()
                    .filter_map(|id| index.get(id.as_str()).copied())
                    .collect()
            }));
        }
    }
    let proposed = siblings::joined(below, proposed, &same, &vectors);
    let proposed = merge(proposed, steps).await?;
    let mut matched = identities(below, &proposed, previous, ids, depth).into_iter();
    Ok(proposed
        .into_iter()
        .filter_map(|(name, children)| {
            // A broader topic of one member is that member carried up: it
            // keeps no name of its own, and its member's row names the
            // topic above as its parent.
            if let [only] = children.as_slice() {
                return Some(Node {
                    children: vec![*only],
                    carried: true,
                    ..below[*only].clone()
                });
            }
            Some(Node {
                centroid: cluster::mean(children.iter().map(|c| below[*c].centroid.as_slice()))
                    .unwrap_or_else(|| below[children[0]].centroid.clone()),
                named_from: children
                    .iter()
                    .flat_map(|c| below[*c].named_from.iter().cloned())
                    .collect(),
                name: Some(name),
                children,
                id: matched.next()?,
                carried: false,
            })
        })
        .collect())
}

/// Topics carried up to the top level beside broader ones, each put under
/// the broader topic of the top level whose centre is nearest, when it is
/// as alike to it as one subject's groups are ([`COHESION`]) or as that
/// topic's least alike member is: a stray at the top is then a member like
/// the others. One alike to none stays a topic of its own at the top.
pub(super) fn attach_strays(levels: &mut [Vec<Node>]) {
    let Some(top) = levels.last_mut() else {
        return;
    };
    if top.iter().all(|node| node.carried) || top.iter().all(|node| !node.carried) {
        return;
    }
    let depth = levels.len() - 1;
    let (below, above) = levels.split_at_mut(depth);
    let (Some(below), Some(top)) = (below.last(), above.first_mut()) else {
        return;
    };
    // The least alike member of each broader topic, as the bar to join it.
    let bars: Vec<Option<f32>> = top
        .iter()
        .map(|node| {
            (!node.carried).then(|| {
                node.children
                    .iter()
                    .map(|child| cluster::dot(&below[*child].centroid, &node.centroid))
                    .fold(f32::INFINITY, f32::min)
            })
        })
        .collect();
    let mut attached: Vec<(usize, usize)> = Vec::new();
    for (stray, node) in top.iter().enumerate().filter(|(_, node)| node.carried) {
        let best = bars
            .iter()
            .enumerate()
            .filter_map(|(at, bar)| Some((at, (*bar)?)))
            .map(|(at, bar)| (at, bar, cluster::dot(&node.centroid, &top[at].centroid)))
            .max_by(|a, b| a.2.total_cmp(&b.2));
        if let Some((at, bar, similarity)) = best
            && similarity >= bar.min(COHESION)
        {
            attached.push((stray, at));
        }
    }
    for (stray, at) in &attached {
        let children = top[*stray].children.clone();
        top[*at].children.extend(children);
    }
    let strays: Vec<usize> = attached.iter().map(|(stray, _)| *stray).collect();
    let mut index = 0;
    top.retain(|_| {
        let keep = !strays.contains(&index);
        index += 1;
        keep
    });
}

/// The ids of the broader topics of more than one member, in order:
/// matched against the earlier topics at this level by their members, where
/// a member carried up in a level's place had its parent further up.
fn identities(
    below: &[Node],
    proposed: &[(Name, Vec<usize>)],
    previous: &[TopicRow],
    ids: &mut Ids,
    depth: usize,
) -> Vec<String> {
    let level_of: HashMap<&str, i16> = previous.iter().map(|t| (t.id.as_str(), t.level)).collect();
    let earlier_parent: HashMap<&str, &str> = previous
        .iter()
        .filter_map(|t| Some((t.id.as_str(), t.parent_id.as_deref()?)))
        .filter(|(_, parent)| {
            level_of
                .get(parent)
                .is_some_and(|level| usize::try_from(*level).ok() == Some(depth))
        })
        .collect();
    let mut held: HashMap<&str, usize> = HashMap::new();
    for node in below {
        if let Some(parent) = earlier_parent.get(node.id.as_str()) {
            *held.entry(parent).or_default() += 1;
        }
    }
    let grouped: Vec<&(Name, Vec<usize>)> = proposed
        .iter()
        .filter(|(_, children)| children.len() > 1)
        .collect();
    let members_before: Vec<Vec<Option<&str>>> = grouped
        .iter()
        .map(|(_, children)| {
            children
                .iter()
                .map(|child| earlier_parent.get(below[*child].id.as_str()).copied())
                .collect()
        })
        .collect();
    stable(&members_before, &held, ids, depth)
}

/// Each topic's vector for grouping: its name and description embedded, or
/// its centre while it has no name.
async fn name_vectors<E, EF, N, G>(
    below: &[Node],
    steps: &Steps<E, N, G>,
) -> Result<Vec<Vec<f32>>, Halt>
where
    E: Fn(Vec<String>) -> EF,
    EF: Future<Output = Result<Vec<Vec<f32>>, Halt>>,
{
    let texts: Vec<String> = below
        .iter()
        .filter_map(|node| {
            node.name
                .as_ref()
                .map(|name| format!("{}: {}", name.title, name.description))
        })
        .collect();
    let mut embedded = (steps.embed)(texts).await?.into_iter();
    below
        .iter()
        .map(|node| match node.name {
            Some(_) => embedded
                .next()
                .ok_or_else(|| Halt("the embedding model returned too few vectors".into())),
            None => Ok(node.centroid.clone()),
        })
        .collect()
}

/// Merge broader topics proposed in different neighbourhoods whose names
/// are near duplicates, keeping the name of the one with most members.
async fn merge<E, EF, N, G>(
    proposed: Vec<(Name, Vec<usize>)>,
    steps: &Steps<E, N, G>,
) -> Result<Vec<(Name, Vec<usize>)>, Halt>
where
    E: Fn(Vec<String>) -> EF,
    EF: Future<Output = Result<Vec<Vec<f32>>, Halt>>,
{
    if proposed.len() < 2 {
        return Ok(proposed);
    }
    let vectors = (steps.embed)(
        proposed
            .iter()
            .map(|(name, _)| format!("{}: {}", name.title, name.description))
            .collect(),
    )
    .await?;
    let mut root: Vec<usize> = (0..proposed.len()).collect();
    for a in 0..proposed.len() {
        for b in a + 1..proposed.len() {
            let same_title = proposed[a]
                .0
                .title
                .eq_ignore_ascii_case(&proposed[b].0.title);
            if same_title || cluster::dot(&vectors[a], &vectors[b]) >= MERGE {
                let (x, y) = (find(&mut root, a), find(&mut root, b));
                root[x.max(y)] = x.min(y);
            }
        }
    }
    let mut merged: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..proposed.len() {
        let at = find(&mut root, index);
        merged.entry(at).or_default().push(index);
    }
    Ok(merged
        .into_values()
        .map(|parts| {
            let largest = parts
                .iter()
                .copied()
                .max_by_key(|part| (proposed[*part].1.len(), std::cmp::Reverse(*part)))
                .unwrap_or(parts[0]);
            let children = parts
                .iter()
                .flat_map(|part| proposed[*part].1.clone())
                .collect();
            (proposed[largest].0.clone(), children)
        })
        .collect())
}

/// The root of `at` in a union-find forest, flattening the path to it.
pub(super) fn find(root: &mut [usize], mut at: usize) -> usize {
    while root[at] != at {
        root[at] = root[root[at]];
        at = root[at];
    }
    at
}
