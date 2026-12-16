//! Topics named alike joined: k-means can split one subject in two, and
//! the names then say so where the vectors did not. Base topics whose names
//! embed nearly alike are joined before any level is built; siblings the
//! grouping names as one subject in other words are joined as the level
//! above them is built.
use super::super::cluster;
use super::super::naming::Name;
use super::{Halt, MERGE, Node, Phrase, SAME, Steps};
use std::collections::BTreeMap;
use std::future::Future;

/// The base topics with those whose names and descriptions embed at least
/// [`MERGE`] alike joined into the one holding most phrases, which keeps its
/// id and name; the rest are kept as they were.
pub(super) async fn deduplicated<E, EF, N, G>(
    base: Vec<Node>,
    phrases: &[Phrase],
    steps: &Steps<E, N, G>,
) -> Result<Vec<Node>, Halt>
where
    E: Fn(Vec<String>) -> EF,
    EF: Future<Output = Result<Vec<Vec<f32>>, Halt>>,
{
    let named: Vec<usize> = (0..base.len())
        .filter(|index| base[*index].name.is_some())
        .collect();
    if named.len() < 2 {
        return Ok(base);
    }
    let vectors = (steps.embed)(
        named
            .iter()
            .filter_map(|index| base[*index].name.as_ref())
            .map(|name| format!("{}: {}", name.title, name.description))
            .collect(),
    )
    .await?;
    if vectors.len() != named.len() {
        return Err(Halt("the embedding model returned too few vectors".into()));
    }
    let mut root: Vec<usize> = (0..base.len()).collect();
    for a in 0..named.len() {
        for b in a + 1..named.len() {
            let (x, y) = (named[a], named[b]);
            let same_title = base[x].name.as_ref().map(|name| name.title.to_lowercase())
                == base[y].name.as_ref().map(|name| name.title.to_lowercase());
            if same_title || cluster::dot(&vectors[a], &vectors[b]) >= MERGE {
                let (x, y) = (
                    super::levels::find(&mut root, x),
                    super::levels::find(&mut root, y),
                );
                root[x.max(y)] = x.min(y);
            }
        }
    }
    let mut joined: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..base.len() {
        let at = super::levels::find(&mut root, index);
        joined.entry(at).or_default().push(index);
    }
    let mut nodes: Vec<Option<Node>> = base.into_iter().map(Some).collect();
    let mut kept = Vec::with_capacity(joined.len());
    for parts in joined.into_values() {
        let Some(largest) = parts.iter().copied().max_by_key(|part| {
            (
                nodes[*part].as_ref().map_or(0, |node| node.children.len()),
                std::cmp::Reverse(*part),
            )
        }) else {
            continue;
        };
        let Some(mut node) = nodes[largest].take() else {
            continue;
        };
        for part in parts {
            if let Some(other) = nodes[part].take() {
                node.children.extend(other.children);
                node.named_from.extend(other.named_from);
            }
        }
        if let Some(centre) = cluster::mean(
            node.children
                .iter()
                .map(|member| phrases[*member].vector.as_slice()),
        ) {
            node.centroid = centre;
        }
        kept.push(node);
    }
    Ok(kept)
}

/// The topics below a level with each set the grouping named as one
/// subject joined into the one holding most, which keeps its id and name,
/// where their names embed at least [`SAME`] alike (a member carried up
/// from further down is never joined); and the broader topics proposed
/// over them, their members' indexes as they are after joining.
pub(super) fn joined(
    below: &mut Vec<Node>,
    proposed: Vec<(Name, Vec<usize>)>,
    same: &[Vec<usize>],
    vectors: &[Vec<f32>],
) -> Vec<(Name, Vec<usize>)> {
    let mut root: Vec<usize> = (0..below.len()).collect();
    let mut any = false;
    for set in same {
        for (place, a) in set.iter().enumerate() {
            for b in &set[place + 1..] {
                let joinable = a != b
                    && !below[*a].carried
                    && !below[*b].carried
                    && cluster::dot(&vectors[*a], &vectors[*b]) >= SAME;
                if joinable {
                    let (x, y) = (
                        super::levels::find(&mut root, *a),
                        super::levels::find(&mut root, *b),
                    );
                    root[x.max(y)] = x.min(y);
                    any |= x != y;
                }
            }
        }
    }
    if !any {
        return proposed;
    }
    let mut parts: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..below.len() {
        let at = super::levels::find(&mut root, index);
        parts.entry(at).or_default().push(index);
    }
    let mut nodes: Vec<Option<Node>> = std::mem::take(below).into_iter().map(Some).collect();
    let mut moved = vec![0usize; nodes.len()];
    for parts in parts.into_values() {
        let largest = parts
            .iter()
            .copied()
            .max_by_key(|part| {
                (
                    nodes[*part].as_ref().map_or(0, |node| node.children.len()),
                    std::cmp::Reverse(*part),
                )
            })
            .unwrap_or(parts[0]);
        let Some(mut node) = nodes[largest].take() else {
            continue;
        };
        // The joined centre: the parts' centres weighted by what they hold.
        let mut weighted = vec![0.0f32; node.centroid.len()];
        for part in &parts {
            let held = if *part == largest {
                Some(&node)
            } else {
                nodes[*part].as_ref()
            };
            if let Some(held) = held {
                #[expect(clippy::cast_precision_loss, reason = "a small member count")]
                let weight = held.children.len() as f32;
                for (total, value) in weighted.iter_mut().zip(&held.centroid) {
                    *total += value * weight;
                }
            }
        }
        for part in &parts {
            if let Some(other) = nodes[*part].take() {
                node.children.extend(other.children);
                node.named_from.extend(other.named_from);
            }
            moved[*part] = below.len();
        }
        if cluster::normalize(&mut weighted) {
            node.centroid = weighted;
        }
        below.push(node);
    }
    proposed
        .into_iter()
        .filter_map(|(name, children)| {
            let mut kept: Vec<usize> = Vec::new();
            for child in children {
                if !kept.contains(&moved[child]) {
                    kept.push(moved[child]);
                }
            }
            (!kept.is_empty()).then_some((name, kept))
        })
        .collect()
}
