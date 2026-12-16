//! Building a group's topic hierarchy from its phrases, Clio's way: base
//! topics by k-means over the phrases' vectors, groups of one subject
//! joined, groups of two subjects split, and phrases no subject fits left
//! out, each named from phrases
//! inside it and near it, and siblings named alike joined; then, level by
//! level, the topics below embedded by their names, split into
//! neighbourhoods by k-means, and each neighbourhood grouped into broader
//! named topics. A broader topic of one member is not kept: its member
//! goes up in its place, so no name stands twice on one path.
//!
//! What a rebuild keeps: a new topic that holds at least half of an earlier
//! topic's members, and is at least half made of them, takes that topic's
//! id (the best such match first, each earlier topic once), and a base
//! topic matched this way keeps its name, so it is not named again. Broader
//! topics are matched the same way by their members.
use super::cluster::{self, Groups};
use super::naming::{Group, Name, ToGroup, ToName};
use identity::{Ids, rows, seed, stable};
use levels::{attach_strays, level};
use mash_history::history::{PhraseKey, TopicRow, chat_key};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::future::Future;

/// Phrases a base topic holds on average when k-means starts, before
/// groups of one subject join.
pub(crate) const BASE_SIZE: usize = 12;
/// Base groups whose centres are at least this alike join: one subject.
pub(crate) const COHESION: f32 = 0.5;
/// A phrase less alike than this to the rest of its group is in no topic.
pub(crate) const OUTLIER: f32 = 0.4;
/// A base group whose two halves' centres are less alike than this holds
/// two subjects and is split.
pub(crate) const SPLIT: f32 = 0.4;
/// A base topic whose phrases are on average less alike than this to its
/// centre is loose: a title joining two subjects with and is refused.
pub(crate) const LOOSE: f32 = 0.6;
/// About how many broadest topics a hierarchy ends with.
pub(crate) const TOP: usize = 10;
/// Topics a neighbourhood holds on average, as in Clio.
pub(crate) const NEIGHBOURHOOD: usize = 40;
/// Broader topics whose names are at least this similar are merged.
pub(crate) const MERGE: f32 = 0.92;
/// Siblings the grouping names as one subject join when their names are at
/// least this similar: names of one subject in other words embed about 0.6
/// alike, and pairs a grouping names by mistake under 0.3.
pub(crate) const SAME: f32 = 0.5;

/// Why a build stopped; nothing of it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Halt(pub(crate) String);

/// One phrase to group, and the base topic it was in before.
#[derive(Debug, Clone)]
pub(crate) struct Phrase {
    pub(crate) key: PhraseKey,
    pub(crate) vector: Vec<f32>,
    pub(crate) previous: Option<String>,
}

/// What a build came to.
#[derive(Debug, Default)]
pub(crate) struct Built {
    pub(crate) topics: Vec<TopicRow>,
    pub(crate) placements: Vec<(PhraseKey, String, f32)>,
}

/// How many levels a hierarchy over `base` topics has, and each level's
/// target count above the base: one level for a handful of topics, two for
/// a few dozen, three beyond, each level shrinking by the same ratio.
pub(crate) fn targets(base: usize) -> Vec<usize> {
    if base <= TOP {
        Vec::new()
    } else if base <= NEIGHBOURHOOD {
        vec![TOP]
    } else {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a level size between TOP and base"
        )]
        let middle = ((base * TOP) as f64).sqrt().round() as usize;
        vec![middle, TOP]
    }
}

/// The steps that call out: embedding texts, naming base topics (a topic
/// left out of the answer stays unnamed) and grouping one neighbourhood.
pub(crate) struct Steps<E, N, G> {
    pub(crate) embed: E,
    pub(crate) name: N,
    pub(crate) group: G,
}

/// A topic of the level being built.
#[derive(Debug, Clone)]
pub(super) struct Node {
    pub(super) id: String,
    pub(super) name: Option<Name>,
    pub(super) centroid: Vec<f32>,
    pub(super) named_from: BTreeSet<String>,
    pub(super) children: Vec<usize>,
    /// The one member below carried up in this level's place, with its id
    /// and name: no row is written for it.
    pub(super) carried: bool,
}

/// Build the hierarchy.
pub(crate) async fn build<E, EF, N, NF, G, GF>(
    group_id: &str,
    phrases: &[Phrase],
    previous: &[TopicRow],
    now: i64,
    steps: &Steps<E, N, G>,
) -> Result<Built, Halt>
where
    E: Fn(Vec<String>) -> EF,
    EF: Future<Output = Result<Vec<Vec<f32>>, Halt>>,
    N: Fn(Vec<ToName>) -> NF,
    NF: Future<Output = Result<HashMap<String, Name>, Halt>>,
    G: Fn(Vec<ToGroup>, usize) -> GF,
    GF: Future<Output = Result<Vec<Group>, Halt>>,
{
    let mut ids = Ids::new("topic", group_id, now, previous);
    let points: Vec<&[f32]> = phrases.iter().map(|p| p.vector.as_slice()).collect();
    let earlier: HashMap<&str, &TopicRow> = previous.iter().map(|t| (t.id.as_str(), t)).collect();
    // Earlier base topics, those holding the most of these phrases first.
    let mut held: HashMap<&str, usize> = HashMap::new();
    for phrase in phrases {
        if let Some(topic) = &phrase.previous {
            *held.entry(topic.as_str()).or_default() += 1;
        }
    }
    let mut seeds: Vec<&TopicRow> = previous
        .iter()
        .filter(|t| t.level == 0 && held.contains_key(t.id.as_str()))
        .collect();
    seeds.sort_by(|a, b| {
        held[b.id.as_str()]
            .cmp(&held[a.id.as_str()])
            .then(a.id.cmp(&b.id))
    });
    let seeds: Vec<Vec<f32>> = seeds.iter().map(|t| t.centroid.clone()).collect();
    let k = phrases.len().div_ceil(BASE_SIZE);
    let groups = cluster::kmeans(&points, k, &seeds, seed(group_id));
    let groups = cluster::cohere(&points, groups, COHESION, seed(group_id));
    let groups = cluster::split(&points, groups, SPLIT, seed(group_id));
    let chats: Vec<String> = phrases
        .iter()
        .map(|phrase| chat_key(&phrase.key.node_id, &phrase.key.chat_id))
        .collect();
    let sources: Vec<&str> = chats.iter().map(String::as_str).collect();
    let (groups, _) = cluster::trimmed(&points, groups, OUTLIER, &sources);
    let members_before: Vec<Vec<Option<&str>>> = groups
        .members
        .iter()
        .map(|members| {
            members
                .iter()
                .map(|i| phrases[*i].previous.as_deref())
                .collect()
        })
        .collect();
    let matched = stable(&members_before, &held, &mut ids, 0);
    let mut base: Vec<Node> = Vec::with_capacity(groups.members.len());
    for (index, members) in groups.members.iter().enumerate() {
        let id = matched[index].clone();
        let name = earlier.get(id.as_str()).and_then(|t| {
            Some(Name {
                title: t.title.clone()?,
                description: t.description.clone()?,
            })
        });
        let named_from = earlier
            .get(id.as_str())
            .filter(|_| name.is_some())
            .map_or_default(|t| t.named_from.iter().cloned().collect());
        base.push(Node {
            id,
            name,
            centroid: groups.centres[index].clone(),
            named_from,
            children: members.clone(),
            carried: false,
        });
    }
    name_base(&mut base, phrases, &groups, steps).await?;
    let base = siblings::deduplicated(base, phrases, steps).await?;
    let mut levels = vec![base];
    for (depth, target) in targets(levels[0].len()).into_iter().enumerate() {
        let Some(below) = levels.last_mut() else {
            break;
        };
        let above = level(below, target, previous, &mut ids, depth + 1, steps).await?;
        levels.push(above);
    }
    attach_strays(&mut levels);
    let mut placements = Vec::with_capacity(phrases.len());
    for node in &levels[0] {
        for member in &node.children {
            let phrase = &phrases[*member];
            let similarity = cluster::dot(&phrase.vector, &node.centroid);
            placements.push((phrase.key.clone(), node.id.clone(), similarity));
        }
    }
    Ok(Built {
        topics: rows(&levels, now),
        placements,
    })
}

/// Name every base topic still without a name, from up to `INSIDE` of its
/// phrases, the most typical first, and `NEARBY` phrases of the topics
/// nearest it.
async fn name_base<E, N, NF, G>(
    base: &mut [Node],
    phrases: &[Phrase],
    groups: &Groups,
    steps: &Steps<E, N, G>,
) -> Result<(), Halt>
where
    N: Fn(Vec<ToName>) -> NF,
    NF: Future<Output = Result<HashMap<String, Name>, Halt>>,
{
    let typical: Vec<Vec<&Phrase>> = base
        .iter()
        .map(|node| {
            let mut members: Vec<&Phrase> = node.children.iter().map(|i| &phrases[*i]).collect();
            members.sort_by(|a, b| {
                cluster::dot(&b.vector, &node.centroid)
                    .total_cmp(&cluster::dot(&a.vector, &node.centroid))
                    .then(a.key.cmp(&b.key))
            });
            members
        })
        .collect();
    let mut tasks = Vec::new();
    let mut shown: HashMap<String, BTreeSet<String>> = HashMap::new();
    for (index, node) in base.iter().enumerate() {
        if node.name.is_some() {
            continue;
        }
        let mut from = BTreeSet::new();
        let inside = distinct(
            &typical[index],
            super::naming::INSIDE,
            &mut from,
            &HashSet::new(),
        );
        let mut neighbours: Vec<usize> = (0..base.len()).filter(|other| *other != index).collect();
        neighbours.sort_by(|a, b| {
            cluster::dot(&groups.centres[*b], &node.centroid)
                .total_cmp(&cluster::dot(&groups.centres[*a], &node.centroid))
        });
        let taken: HashSet<String> = inside.iter().cloned().collect();
        let mut nearby = Vec::new();
        for other in neighbours.into_iter().take(3) {
            let more = distinct(&typical[other], 3, &mut from, &taken);
            nearby.extend(more);
        }
        nearby.truncate(super::naming::NEARBY);
        shown.insert(node.id.clone(), from);
        let members: Vec<&[f32]> = typical[index].iter().map(|p| p.vector.as_slice()).collect();
        let all: Vec<usize> = (0..members.len()).collect();
        tasks.push(ToName {
            id: node.id.clone(),
            phrases: inside,
            nearby,
            loose: cluster::cohesion(&members, &all, &node.centroid) < LOOSE,
        });
    }
    if tasks.is_empty() {
        return Ok(());
    }
    let names = (steps.name)(tasks).await?;
    for node in base.iter_mut() {
        if let Some(name) = names.get(&node.id) {
            node.name = Some(name.clone());
            node.named_from = shown.remove(&node.id).unwrap_or_default();
        }
    }
    Ok(())
}

/// Up to `count` distinct phrase texts, in order, leaving out `taken`;
/// every chat that names a text taken is added to `from`.
fn distinct(
    phrases: &[&Phrase],
    count: usize,
    from: &mut BTreeSet<String>,
    taken: &HashSet<String>,
) -> Vec<String> {
    let mut texts: Vec<String> = Vec::new();
    for phrase in phrases {
        let text = &phrase.key.phrase;
        if taken.contains(text) {
            continue;
        }
        if !texts.contains(text) {
            if texts.len() == count {
                continue;
            }
            texts.push(text.clone());
        }
        from.insert(chat_key(&phrase.key.node_id, &phrase.key.chat_id));
    }
    texts
}

pub(crate) mod identity;
mod levels;
mod siblings;

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
