//! Base topics named alike joined: k-means can split one subject in two,
//! and the names then say so where the vectors did not.
use super::super::cluster;
use super::{Halt, MERGE, Node, Phrase, Steps};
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
