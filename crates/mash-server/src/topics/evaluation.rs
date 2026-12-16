//! The synthetic check of topics, Clio-style: planted chats whose phrases
//! come from known subtopics of known areas (`tools/topic_planted.py
//! plant`), embedded with the installed search model and built into a
//! hierarchy, then the held-out fifth of the chats joining it as new
//! phrases do. It writes what each phrase was given for
//! `tools/topic_planted.py score`.
//!
//! Naming and grouping use the model service named by
//! `MASH_TOPIC_EVAL_BASE_URL` and `MASH_TOPIC_EVAL_MODEL`, with its key in
//! the environment variable `MASH_TOPIC_EVAL_KEY_ENV` names, when they are
//! set. Otherwise they are stood in for without a model: a base topic is
//! named after its most typical phrase and a neighbourhood is grouped by
//! k-means over the names' vectors; the report says which ran.
use super::build::{self, Halt, Phrase, Steps};
use super::cluster;
use super::embed::Embedder;
use super::merging::{Merged, ToMerge};
use super::naming::{self, Group, Name, ToGroup, ToName};
use crate::annotations::writer::To;
use mash_history::history::PhraseKey;
use mash_llm::Endpoint;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};

struct Service {
    base_url: String,
    model: String,
    token: String,
}

fn service() -> Option<Service> {
    let base_url = std::env::var("MASH_TOPIC_EVAL_BASE_URL").ok()?;
    let model = std::env::var("MASH_TOPIC_EVAL_MODEL").ok()?;
    let token = std::env::var(std::env::var("MASH_TOPIC_EVAL_KEY_ENV").ok()?).ok()?;
    Some(Service {
        base_url,
        model,
        token,
    })
}

async fn stand_in_group(
    embedder: &Embedder,
    topics: Vec<ToGroup>,
    want: usize,
) -> Result<Vec<Group>, Halt> {
    let vectors = embedder
        .embed(topics.iter().map(|t| t.title.clone()).collect())
        .await?;
    let points: Vec<&[f32]> = vectors.iter().map(Vec::as_slice).collect();
    let groups = cluster::kmeans(&points, want, &[], 11);
    Ok(groups
        .members
        .iter()
        .zip(&groups.centres)
        .map(|(members, centre)| {
            let typical = members
                .iter()
                .max_by(|a, b| {
                    cluster::dot(&vectors[**a], centre)
                        .total_cmp(&cluster::dot(&vectors[**b], centre))
                })
                .copied()
                .unwrap_or(members[0]);
            Group {
                name: Name {
                    title: format!("Around {}", topics[typical].title),
                    description: format!("Chats around {}.", topics[typical].title),
                },
                members: members.iter().map(|m| topics[*m].id.clone()).collect(),
                same: Vec::new(),
            }
        })
        .collect())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires MASH_TEST_MODELS_DIR and MASH_TOPIC_EVAL_DIR from tools/topic_planted.py plant"]
#[expect(
    clippy::too_many_lines,
    reason = "one evaluation, read, built and written in order"
)]
async fn planted_topics_are_recovered_with_the_search_model() {
    let models = std::env::var_os("MASH_TEST_MODELS_DIR").expect("MASH_TEST_MODELS_DIR");
    let dir = std::path::PathBuf::from(
        std::env::var_os("MASH_TOPIC_EVAL_DIR").expect("MASH_TOPIC_EVAL_DIR"),
    );
    let planted: Vec<Value> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("phrases.json")).unwrap()).unwrap();
    let embedder = Embedder::of(
        Some(std::path::Path::new(&models)),
        &mash_search::config::Embeddings::default(),
    )
    .unwrap();
    let (mut kept, mut held) = (Vec::new(), Vec::new());
    for chat in &planted {
        for phrase in chat["phrases"].as_array().unwrap() {
            let key = PhraseKey {
                node_id: "planted".into(),
                chat_id: chat["chat_id"].as_str().unwrap().into(),
                phrase: phrase.as_str().unwrap().into(),
            };
            if chat["held_out"].as_bool().unwrap_or(false) {
                held.push(key);
            } else {
                kept.push(key);
            }
        }
    }
    let vectors = embedder
        .embed(kept.iter().map(|k| k.phrase.clone()).collect())
        .await
        .unwrap();
    let phrases: Vec<Phrase> = kept
        .iter()
        .zip(vectors)
        .map(|(key, vector)| Phrase {
            key: key.clone(),
            vector,
            previous: None,
        })
        .collect();
    let model = service();
    let requests = AtomicU64::new(0);
    let tokens = AtomicU64::new(0);
    let target = model.as_ref().map(|service| To {
        endpoint: Endpoint {
            base_url: &service.base_url,
            token: &service.token,
            model: &service.model,
            // As the service asks unless configured: reasoning off.
            reasoning: mash_search::config::Reasoning {
                effort: Some(mash_protocol::shared::server::configuration::DEFAULT_EFFORT),
                max_tokens: None,
            },
        },
        meter: None,
        max_reply_tokens: 8_000,
        reasoning_headroom: 0,
    });
    let steps = Steps {
        embed: |texts: Vec<String>| embedder.embed(texts),
        name: |tasks: Vec<ToName>| {
            let endpoint = target.as_ref();
            let (requests, tokens) = (&requests, &tokens);
            async move {
                let Some(endpoint) = endpoint else {
                    return Ok(tasks
                        .into_iter()
                        .map(|task| {
                            let title = task.phrases[0].clone();
                            (
                                task.id,
                                Name {
                                    description: format!("Chats about {title}."),
                                    title,
                                },
                            )
                        })
                        .collect::<HashMap<_, _>>());
                };
                let mut names = HashMap::new();
                for batch in tasks.chunks(naming::PER_REQUEST) {
                    requests.fetch_add(1, Ordering::SeqCst);
                    let written = naming::name(endpoint, batch)
                        .await
                        .map_err(|failed| Halt(failed.error.error.message))?;
                    tokens.fetch_add(
                        written.input_tokens.unwrap_or(0) + written.output_tokens.unwrap_or(0),
                        Ordering::SeqCst,
                    );
                    match written.outcome {
                        Ok(written) => names.extend(written),
                        Err(why) => eprintln!("naming failed: {why}"),
                    }
                }
                Ok(names)
            }
        },
        group: |topics: Vec<ToGroup>, want: usize| {
            let endpoint = target.as_ref();
            let (embedder, requests, tokens) = (&embedder, &requests, &tokens);
            async move {
                let Some(endpoint) = endpoint else {
                    return stand_in_group(embedder, topics, want).await;
                };
                requests.fetch_add(1, Ordering::SeqCst);
                let written = naming::group(endpoint, &topics, want)
                    .await
                    .map_err(|failed| Halt(failed.error.error.message))?;
                tokens.fetch_add(
                    written.input_tokens.unwrap_or(0) + written.output_tokens.unwrap_or(0),
                    Ordering::SeqCst,
                );
                written.outcome.map_err(Halt)
            }
        },
    };
    let started = std::time::Instant::now();
    let built = build::build("planted", &phrases, &[], 1, &steps)
        .await
        .unwrap();
    let elapsed = started.elapsed().as_millis();
    let by_id: HashMap<&str, &mash_history::history::TopicRow> =
        built.topics.iter().map(|t| (t.id.as_str(), t)).collect();
    let rows: Vec<Value> = built
        .placements
        .iter()
        .map(|(key, base, _)| {
            let mut path = BTreeMap::new();
            let mut at = by_id.get(base.as_str()).copied();
            while let Some(topic) = at {
                path.insert(topic.level.to_string(), topic.id.clone());
                at = topic
                    .parent_id
                    .as_deref()
                    .and_then(|p| by_id.get(p).copied());
            }
            json!({"chat_id": key.chat_id, "phrase": key.phrase, "path": path})
        })
        .collect();
    let held_vectors = embedder
        .embed(held.iter().map(|k| k.phrase.clone()).collect())
        .await
        .unwrap();
    let bases: Vec<&mash_history::history::TopicRow> =
        built.topics.iter().filter(|t| t.level == 0).collect();
    let held_rows: Vec<Value> = held
        .iter()
        .zip(&held_vectors)
        .map(|(key, vector)| {
            let best = bases
                .iter()
                .map(|t| (t.id.as_str(), cluster::dot(vector, &t.centroid)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let joined = best
                .filter(|(_, s)| *s >= super::recipe::JOIN)
                .map(|(id, _)| id);
            json!({"chat_id": key.chat_id, "phrase": key.phrase, "joined": joined,
                   "similarity": best.map(|(_, s)| s)})
        })
        .collect();
    // How alike each base topic's phrases are to its centre, on average.
    let mut similarity: HashMap<&str, (f32, f32)> = HashMap::new();
    for (_, base, alike) in &built.placements {
        let entry = similarity.entry(base.as_str()).or_default();
        entry.0 += alike;
        entry.1 += 1.0;
    }
    let topics: Vec<Value> = built
        .topics
        .iter()
        .map(|t| {
            let cohesion = similarity
                .get(t.id.as_str())
                .map(|(sum, count)| sum / count);
            json!({"id": t.id, "level": t.level, "parent_id": t.parent_id, "title": t.title,
                   "description": t.description, "cohesion": cohesion})
        })
        .collect();
    let (subject_rows, held_subjects, subject_titles) =
        subjects(&planted, &embedder, target.as_ref(), &requests, &tokens).await;
    let report = json!({
        "naming": if model.is_some() { "model" } else { "stand-in without a model" },
        "subjects": subject_rows,
        "held_out_subjects": held_subjects,
        "subject_titles": subject_titles,
        "requests": requests.load(Ordering::SeqCst),
        "tokens": tokens.load(Ordering::SeqCst),
        "build_milliseconds": elapsed,
        "phrases": rows,
        "held_out": held_rows,
        "topics": topics,
    });
    std::fs::write(
        dir.join("assignments.json"),
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .unwrap();
}

#[expect(
    clippy::too_many_lines,
    reason = "one subject check, read, merged and joined in order"
)]
/// Merge the planted chats' subject spellings, the held-out chats' joining
/// afterwards; with the model service when one is named, else by
/// embeddings alone (spellings at least 0.85 alike, transitively).
async fn subjects(
    planted: &[Value],
    embedder: &Embedder,
    endpoint: Option<&To<'_>>,
    requests: &AtomicU64,
    tokens: &AtomicU64,
) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let (mut kept, mut held) = (Vec::new(), Vec::new());
    for chat in planted {
        for subject in chat["subjects"].as_array().into_iter().flatten() {
            let key = PhraseKey {
                node_id: "planted".into(),
                chat_id: chat["chat_id"].as_str().unwrap().into(),
                phrase: subject.as_str().unwrap().into(),
            };
            if chat["held_out"].as_bool().unwrap_or(false) {
                held.push(key);
            } else {
                kept.push(key);
            }
        }
    }
    let vectors = embedder
        .embed(kept.iter().map(|k| k.phrase.clone()).collect())
        .await
        .unwrap();
    let phrases: Vec<Phrase> = kept
        .iter()
        .zip(vectors)
        .map(|(key, vector)| Phrase {
            key: key.clone(),
            vector,
            previous: None,
        })
        .collect();
    let built = super::subjects::build(
        "planted",
        &phrases,
        &[],
        1,
        |spellings: Vec<ToMerge>| async move {
            if let Some(endpoint) = endpoint {
                requests.fetch_add(1, Ordering::SeqCst);
                let written = super::merging::merge(endpoint, &spellings)
                    .await
                    .map_err(|failed| Halt(failed.error.error.message))?;
                tokens.fetch_add(
                    written.input_tokens.unwrap_or(0) + written.output_tokens.unwrap_or(0),
                    Ordering::SeqCst,
                );
                return written.outcome.map_err(Halt);
            }
            let vectors = embedder
                .embed(spellings.iter().map(|s| s.text.clone()).collect())
                .await?;
            let mut root: Vec<usize> = (0..spellings.len()).collect();
            for a in 0..spellings.len() {
                for b in a + 1..spellings.len() {
                    if cluster::dot(&vectors[a], &vectors[b]) >= 0.85 {
                        let (x, y) = (root[a], root[b]);
                        for r in &mut root {
                            if *r == y.max(x) {
                                *r = y.min(x);
                            }
                        }
                    }
                }
            }
            let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for (index, r) in root.iter().enumerate() {
                groups.entry(*r).or_default().push(index);
            }
            Ok(groups
                .into_values()
                .map(|members| Merged {
                    title: spellings[members[0]].text.clone(),
                    description: "A planted subject.".into(),
                    members: members.iter().map(|m| spellings[*m].id.clone()).collect(),
                })
                .collect())
        },
    )
    .await
    .unwrap();
    let rows: Vec<Value> = built
        .placements
        .iter()
        .map(
            |(key, id, _)| json!({"chat_id": key.chat_id, "variant": key.phrase, "subject_id": id}),
        )
        .collect();
    let placed: Vec<(&str, &[f32], &str)> = built
        .placements
        .iter()
        .filter_map(|(key, id, _)| {
            let phrase = phrases.iter().find(|p| p.key == *key)?;
            Some((id.as_str(), phrase.vector.as_slice(), key.phrase.as_str()))
        })
        .collect();
    let held_vectors = embedder
        .embed(held.iter().map(|k| k.phrase.clone()).collect())
        .await
        .unwrap();
    let held_rows = held
        .iter()
        .zip(&held_vectors)
        .map(|(key, vector)| {
            let same = placed
                .iter()
                .find(|(_, _, text)| {
                    super::subjects::spelling(text) == super::subjects::spelling(&key.phrase)
                })
                .map(|(id, ..)| *id);
            let near = placed
                .iter()
                .map(|(id, v, _)| (*id, cluster::dot(vector, v)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|(_, s)| *s >= super::subjects::JOIN)
                .map(|(id, _)| id);
            json!({"variant": key.phrase, "joined": same.or(near)})
        })
        .collect();
    let titles = built
        .topics
        .iter()
        .map(|t| json!({"id": t.id, "title": t.title}))
        .collect();
    (rows, held_rows, titles)
}
