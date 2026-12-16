//! Merging the spellings of choices' subjects into subjects, with the
//! pipeline topics use, flat: the same spelling (ignoring case, spacing and
//! punctuation at its ends) is one spelling however many chats use it;
//! spellings are embedded with the search model and split into
//! neighbourhoods of about 40 by k-means, and the annotation service puts
//! together those in a neighbourhood that name the same thing, with a
//! canonical name. Groups named alike across neighbourhoods are one
//! subject. A spelling alone in its neighbourhood is a subject of its own,
//! named as spelled, without a request.
//!
//! What a rebuild keeps is what topics keep: a subject holding at least half
//! of an earlier subject's mentions, and at least half made of them, takes
//! its id and keeps its canonical name.
use super::build::identity::{Ids, seed, stable};
use super::build::{Built, Halt, NEIGHBOURHOOD, Phrase};
use super::cluster;
use super::merging::{Merged, ToMerge};
use mash_app::topic_history::{TopicRow, chat_key};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;

/// A new spelling joins the subject of the nearest spelling at least this
/// similar to it, or of the same spelling.
pub(crate) const JOIN: f32 = 0.9;

/// A spelling as it is compared: lower case, spaces collapsed, quotes and
/// full stops at its ends dropped.
pub(crate) fn spelling(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(['"', '\'', '`', '.'])
        .to_lowercase()
}

/// One distinct spelling: its mentions, as written most often, and its vector.
struct Spelling {
    text: String,
    mentions: Vec<usize>,
    vector: Vec<f32>,
}

fn spellings(phrases: &[Phrase]) -> Vec<Spelling> {
    let mut by: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, phrase) in phrases.iter().enumerate() {
        by.entry(spelling(&phrase.key.phrase))
            .or_default()
            .push(index);
    }
    by.into_values()
        .map(|mentions| {
            let mut written: BTreeMap<&str, usize> = BTreeMap::new();
            for mention in &mentions {
                *written
                    .entry(phrases[*mention].key.phrase.as_str())
                    .or_default() += 1;
            }
            let text = written
                .iter()
                .max_by_key(|(text, count)| (**count, std::cmp::Reverse(**text)))
                .map_or_default(|(text, _)| (*text).to_owned());
            Spelling {
                text,
                vector: phrases[mentions[0]].vector.clone(),
                mentions,
            }
        })
        .collect()
}

/// Merge the spellings of `phrases` into subjects. `merge` asks the
/// service about one neighbourhood.
#[expect(
    clippy::too_many_lines,
    reason = "spellings, neighbourhoods, merging and ids, in the order they are built"
)]
pub(crate) async fn build<M, MF>(
    group_id: &str,
    phrases: &[Phrase],
    previous: &[TopicRow],
    now: i64,
    merge: M,
) -> Result<Built, Halt>
where
    M: Fn(Vec<ToMerge>) -> MF,
    MF: Future<Output = Result<Vec<Merged>, Halt>>,
{
    let spelled = spellings(phrases);
    let points: Vec<&[f32]> = spelled.iter().map(|s| s.vector.as_slice()).collect();
    let neighbourhoods = cluster::kmeans(
        &points,
        spelled.len().div_ceil(NEIGHBOURHOOD),
        &[],
        seed(group_id),
    );
    // Each subject: its name, the spellings in it, and the chats whose
    // spellings its naming was shown.
    let mut proposed: Vec<(Merged, Vec<usize>, BTreeSet<String>)> = Vec::new();
    for members in &neighbourhoods.members {
        let shown: BTreeSet<String> = members
            .iter()
            .flat_map(|s| spelled[*s].mentions.iter())
            .map(|m| chat_key(&phrases[*m].key.node_id, &phrases[*m].key.chat_id))
            .collect();
        if let [only] = members.as_slice() {
            let text = spelled[*only].text.clone();
            proposed.push((
                Merged {
                    description: format!("Choices about {text}."),
                    title: text,
                    members: Vec::new(),
                },
                vec![*only],
                shown,
            ));
            continue;
        }
        let asked: Vec<ToMerge> = members
            .iter()
            .map(|s| ToMerge {
                id: s.to_string(),
                text: spelled[*s].text.clone(),
            })
            .collect();
        for merged in merge(asked).await? {
            let inside = merged
                .members
                .iter()
                .filter_map(|id| id.parse::<usize>().ok())
                .collect();
            proposed.push((merged, inside, shown.clone()));
        }
    }
    // Groups named alike in different neighbourhoods are one subject.
    let mut named: BTreeMap<String, usize> = BTreeMap::new();
    let mut subjects: Vec<(Merged, Vec<usize>, BTreeSet<String>)> = Vec::new();
    for (merged, inside, shown) in proposed {
        if inside.is_empty() {
            continue;
        }
        if let Some(at) = named.get(&spelling(&merged.title)) {
            subjects[*at].1.extend(inside);
            subjects[*at].2.extend(shown);
        } else {
            named.insert(spelling(&merged.title), subjects.len());
            subjects.push((merged, inside, shown));
        }
    }
    let earlier: HashMap<&str, &TopicRow> = previous.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut held: HashMap<&str, usize> = HashMap::new();
    for phrase in phrases {
        if let Some(subject) = &phrase.previous {
            *held.entry(subject.as_str()).or_default() += 1;
        }
    }
    let before: Vec<Vec<Option<&str>>> = subjects
        .iter()
        .map(|(_, inside, _)| {
            inside
                .iter()
                .flat_map(|s| spelled[*s].mentions.iter())
                .map(|m| phrases[*m].previous.as_deref())
                .collect()
        })
        .collect();
    let mut ids = Ids::new("subject", group_id, now, previous);
    let matched = stable(&before, &held, &mut ids, 0);
    let mut built = Built::default();
    for ((merged, inside, shown), id) in subjects.into_iter().zip(matched) {
        let kept = earlier.get(id.as_str()).and_then(|t| {
            Some((
                t.title.clone()?,
                t.description.clone()?,
                t.named_from.clone(),
            ))
        });
        let (title, description, named_from) = kept.unwrap_or_else(|| {
            (
                merged.title,
                merged.description,
                shown.into_iter().collect(),
            )
        });
        let centroid = cluster::mean(inside.iter().map(|s| spelled[*s].vector.as_slice()))
            .unwrap_or_else(|| spelled[inside[0]].vector.clone());
        for mention in inside.iter().flat_map(|s| spelled[*s].mentions.iter()) {
            let phrase = &phrases[*mention];
            built.placements.push((
                phrase.key.clone(),
                id.clone(),
                cluster::dot(&phrase.vector, &centroid),
            ));
        }
        built.topics.push(TopicRow {
            id,
            level: 0,
            parent_id: None,
            title: Some(title),
            description: Some(description),
            centroid,
            named_from,
            written_at: now,
        });
    }
    Ok(built)
}

#[cfg(test)]
#[path = "subjects_tests.rs"]
mod tests;
