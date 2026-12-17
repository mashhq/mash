//! The candidate chapters a chat search tests, seeded without a model:
//! search hits for the question and its subqueries, chapters whose notes
//! hold the plan's words or kinds, chapters that stored claims cite, the
//! chats of the topics the words match in the topic hierarchy, and of the
//! topics beside and above those. The seed lists are merged by reciprocal
//! rank fusion, and each candidate keeps why it was one. A chat without
//! chapters is one unit.
use super::super::lookups::text;
use super::super::plan::{Facet, Method};
use super::super::run::Run;
use super::super::statements_search;
use crate::AppError;
use crate::analytics::ChatRef;
use std::collections::{BTreeMap, BTreeSet};

/// Candidate chapters at most, and chats whose chapters are read.
pub(super) const MAX_POOL: usize = 300;
const MAX_CHATS: usize = 120;
/// Search hits read per query.
const HITS: usize = 30;
/// Reciprocal rank fusion's constant.
const FUSION: f64 = 60.0;

/// Chats whose chapters join the pool: `read_chats` reads a fixed number,
/// the search's first ones when no earlier step pinned them down.
pub(super) fn chats_read(method: &Method) -> usize {
    match method {
        Method::ReadChats { chats, .. } => *chats as usize,
        _ => MAX_CHATS,
    }
}

/// One candidate: a chapter, by its chat and its first message.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::core::questions) struct Chapter {
    pub source_id: String,
    pub chat_id: String,
    pub node: Option<String>,
    /// Its first message, as chapter notes and search name it.
    pub message_id: String,
    pub first: i64,
    pub last: i64,
    /// Why it is a candidate: search, notes, claims, topics or the step
    /// that pinned its chat.
    pub seeds: Vec<String>,
    pub score: f64,
}

/// The pool, ranked, and the history revision it was read at.
#[derive(Clone)]
pub(in crate::core::questions) struct Pool {
    pub chapters: Vec<Chapter>,
    pub revision: Option<String>,
    pub seeds: Vec<String>,
}

/// A place a seed points at: a chapter by its first message, a position in
/// a chat, or a whole chat.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    Chapter(String),
    At(i64),
    Chat,
}

type Key = (String, String);
/// A seed: the chat, the machine holding it, and the place in it.
type Seed = (Key, Option<String>, Place);
/// A seed list, named by where it came from.
type List = (String, Vec<Seed>);

/// A place after fusion, with its score and why it was seeded.
struct Fused {
    key: Key,
    node: Option<String>,
    place: Place,
    score: f64,
    reasons: Vec<String>,
}

/// Build the pool for a `read_search` or `read_chats` step. `pinned` are
/// chats an earlier step chose: only they are read, whole.
pub(in crate::core::questions) async fn build(
    run: &mut Run<'_>,
    question: &str,
    subqueries: &[String],
    method: &Method,
    pinned: Option<Vec<ChatRef>>,
    chat_limit: usize,
) -> Result<Pool, AppError> {
    let sources = sources(run).await?;
    let mut lists: Vec<List> = Vec::new();
    let mut revision = None;
    if let Some(chats) = &pinned {
        let list = chats
            .iter()
            .map(|chat| {
                (
                    (chat.source_id.clone(), chat.chat_id.clone()),
                    None,
                    Place::Chat,
                )
            })
            .collect();
        lists.push(("pinned".into(), list));
    } else {
        let queries: Vec<&str> = std::iter::once(question)
            .chain(subqueries.iter().map(String::as_str))
            .collect();
        for query in queries {
            // A failed search is not evidence that the history has no
            // matching chats. Let the step report the search's failure.
            let hits = Box::pin(searched(run, query, &sources)).await?;
            lists.push(("search".into(), hits));
        }
        if let Method::ReadSearch { words, facets, .. } = method {
            revision = stored(run, words, facets, &mut lists).await?;
        }
    }
    let fused = fuse(&lists);
    let mut chats: Vec<(Key, Option<String>)> = Vec::new();
    for seed in &fused {
        if !chats.iter().any(|(known, _)| *known == seed.key) {
            chats.push((seed.key.clone(), seed.node.clone()));
        }
    }
    let mut chapters = Vec::new();
    for (key, node) in chats.into_iter().take(chat_limit) {
        let node = node.or_else(|| {
            sources
                .iter()
                .find(|(_, id)| *id == key.0)
                .map(|(node, _)| node.clone())
        });
        let bounds = boundaries(run, &key, node.clone()).await;
        let seeded: Vec<&Fused> = fused.iter().filter(|seed| seed.key == key).collect();
        chapters.extend(placed(&key, node.as_ref(), &bounds, &seeded));
    }
    chapters.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(a.chat_id.cmp(&b.chat_id))
            .then(a.first.cmp(&b.first))
    });
    chapters.truncate(MAX_POOL);
    let seeds = lists
        .iter()
        .filter(|(_, list)| !list.is_empty())
        .map(|(name, _)| name.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if revision.is_none() {
        revision = crate::core::insights::revision(run.configuration, run.nodes.clone())
            .await
            .ok();
    }
    Ok(Pool {
        chapters,
        revision,
        seeds,
    })
}

/// The seeds stored notes, claims and topics give; and the history
/// revision they were read at.
async fn stored(
    run: &mut Run<'_>,
    words: &[String],
    facets: &[Facet],
    lists: &mut Vec<List>,
) -> Result<Option<String>, AppError> {
    let kinds: Vec<&str> = facets
        .iter()
        .filter_map(|facet| match facet {
            Facet::Friction => Some("friction"),
            Facet::Choice => Some("choice"),
            _ => None,
        })
        .collect();
    if words.is_empty() && kinds.is_empty() {
        return Ok(None);
    }
    let rows = u32::try_from(MAX_POOL).unwrap_or(u32::MAX);
    let (sql, parameters) = statements_search::noted_chapters(&kinds, words);
    let scope = run.scope.clone();
    let noted = run
        .query(sql, parameters, Some(scope.clone()), rows)
        .await?;
    let list = noted
        .rows
        .iter()
        .filter_map(|row| {
            let key = (
                text(&noted, row, "source_id")?,
                text(&noted, row, "chat_id")?,
            );
            Some((
                key,
                text(&noted, row, "node"),
                Place::Chapter(text(&noted, row, "chapter")?),
            ))
        })
        .collect();
    lists.push(("notes".into(), list));
    let (sql, parameters) = statements_search::cited_places(facets, words);
    let cited = run
        .query(sql, parameters, Some(scope.clone()), rows)
        .await?;
    let list = cited
        .rows
        .iter()
        .filter_map(|row| {
            let key = (
                text(&cited, row, "source_id")?,
                text(&cited, row, "chat_id")?,
            );
            let at = text(&cited, row, "ordinal")?.parse::<i64>().ok()?;
            Some((key, text(&cited, row, "node"), Place::At(at)))
        })
        .collect();
    lists.push(("claims".into(), list));
    if !words.is_empty() {
        let (sql, parameters) = super::super::statements::topic_chats(words);
        let topics = run.query(sql, parameters, Some(scope), rows).await?;
        lists.extend(topic_lists(&topics));
    }
    Ok(Some(noted.provenance.source_revision))
}

/// The chats of the matched topics, then those of the topics beside and
/// above them: separate seeds, so a search that misses on the first moves
/// on to the second.
fn topic_lists(topics: &crate::analytics::ResultSet) -> [List; 2] {
    let (mut matched, mut nearby) = (Vec::new(), Vec::new());
    for row in &topics.rows {
        let (Some(source_id), Some(chat_id)) =
            (text(topics, row, "source_id"), text(topics, row, "chat_id"))
        else {
            continue;
        };
        let seed = ((source_id, chat_id), text(topics, row, "node"), Place::Chat);
        if text(topics, row, "near").as_deref() == Some("0") {
            matched.push(seed);
        } else {
            nearby.push(seed);
        }
    }
    [("topics".into(), matched), ("nearby topics".into(), nearby)]
}

/// A chat's chapters that a seed points at, scored by the seeds.
fn placed(
    key: &Key,
    node: Option<&String>,
    bounds: &[(i64, i64, String)],
    seeded: &[&Fused],
) -> Vec<Chapter> {
    let mut chapters = Vec::new();
    for (first, last, message_id) in bounds {
        let mut score = 0.0;
        let mut seeds = BTreeSet::new();
        for seed in seeded {
            let hit = match &seed.place {
                Place::Chapter(id) => id == message_id,
                Place::At(at) => (*first..=*last).contains(at),
                Place::Chat => true,
            };
            if hit {
                score += seed.score;
                seeds.extend(seed.reasons.iter().cloned());
            }
        }
        if seeds.is_empty() {
            continue;
        }
        chapters.push(Chapter {
            source_id: key.0.clone(),
            chat_id: key.1.clone(),
            node: node.cloned(),
            message_id: message_id.clone(),
            first: *first,
            last: *last,
            seeds: seeds.into_iter().collect(),
            score,
        });
    }
    chapters
}

/// Merge ranked lists: each place scores 1/(60 + rank) in each list.
fn fuse(lists: &[List]) -> Vec<Fused> {
    let mut fused: BTreeMap<(Key, Place), Fused> = BTreeMap::new();
    for (name, list) in lists {
        for (rank, (key, node, place)) in list.iter().enumerate() {
            let entry = fused
                .entry((key.clone(), place.clone()))
                .or_insert_with(|| Fused {
                    key: key.clone(),
                    node: node.clone(),
                    place: place.clone(),
                    score: 0.0,
                    reasons: Vec::new(),
                });
            #[expect(clippy::cast_precision_loss, reason = "a rank")]
            let weight = 1.0 / (FUSION + rank as f64 + 1.0);
            entry.score += weight;
            if !entry.reasons.contains(name) {
                entry.reasons.push(name.clone());
            }
            if entry.node.is_none() {
                entry.node.clone_from(node);
            }
        }
    }
    let mut fused: Vec<Fused> = fused.into_values().collect();
    fused.sort_by(|a, b| b.score.total_cmp(&a.score));
    fused
}

/// Machines and the sources the analytical views name their chats by.
async fn sources(run: &Run<'_>) -> Result<Vec<(String, String)>, AppError> {
    let result = run
        .query(
            super::super::statements::SOURCES.into(),
            BTreeMap::new(),
            None,
            1024,
        )
        .await?;
    Ok(result
        .rows
        .iter()
        .filter_map(|row| Some((text(&result, row, "node")?, text(&result, row, "id")?)))
        .collect())
}

/// Search hits for `query` within the scope, as chapters of chats.
async fn searched(
    run: &Run<'_>,
    query: &str,
    sources: &[(String, String)],
) -> Result<Vec<(Key, Option<String>, Place)>, AppError> {
    let scope = &run.scope;
    let filters = crate::search_filter::Selection {
        after: scope.start.map(|ms| ms / 1000),
        before: scope.end.map(|ms| ms / 1000),
        project: scope.projects.clone().unwrap_or_default(),
        provider: scope.agents.clone().unwrap_or_default(),
        node: run.nodes.clone().unwrap_or_default(),
        ..crate::search_filter::Selection::default()
    };
    let found = Box::pin(crate::core::search::run(
        run.configuration,
        &crate::core::default_models_path(),
        crate::core::search::Input {
            query: query.to_owned(),
            intent: Some(crate::views::exact::Intent::RelatedDiscussion),
            limit: Some(HITS),
            offset: 0,
            unit: Some(crate::search_results::SearchUnit::Chats),
            fusion: crate::views::config::FusionOverrides::default(),
            ranking: None,
            vector_search: None,
            diagnostics: false,
            filters,
        },
    ))
    .await?;
    let crate::search_results::Results::Chats(hits) = found.results else {
        return Ok(Vec::new());
    };
    let source = |node: &Option<String>| {
        node.as_ref()
            .and_then(|node| sources.iter().find(|(known, _)| known == node))
            .map(|(_, id)| id.clone())
    };
    Ok(hits
        .into_iter()
        .flat_map(|hit| {
            let key_source = source(&hit.node_id);
            let chat = hit.chat_id.clone();
            let node = hit.node_id.clone();
            let mut places: Vec<(Key, Option<String>, Place)> = hit
                .matches
                .iter()
                .filter_map(|found| {
                    Some((
                        (key_source.clone()?, chat.clone()),
                        node.clone(),
                        Place::Chapter(found.chapter.as_ref()?.message_id.clone()),
                    ))
                })
                .collect();
            if places.is_empty()
                && let Some(source) = key_source
            {
                places.push(((source, chat), node, Place::Chat));
            }
            places
        })
        .collect())
}

/// A chat's chapters as (first, last, first message), or the chat as one
/// unit when it has none or they cannot be read.
async fn boundaries(run: &Run<'_>, key: &Key, node: Option<String>) -> Vec<(i64, i64, String)> {
    let found =
        crate::core::inspection::chapters::chapters(run.configuration, key.1.clone(), node).await;
    match found {
        Ok(found) if !found.chapters.is_empty() => found
            .chapters
            .into_iter()
            .map(|chapter| {
                (
                    chapter.first_ordinal,
                    chapter.last_ordinal,
                    chapter.message_id,
                )
            })
            .collect(),
        _ => vec![(0, i64::MAX, String::new())],
    }
}
