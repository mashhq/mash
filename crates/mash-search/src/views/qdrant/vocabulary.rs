//! The lexical matching vocabulary, kept between searches.
//!
//! Prefix and typo matching read every distinct indexed word. That is megabytes
//! of terms and the slowest read of a word search, so a store keeps the list
//! for a bounded time in memory.
//!
//! A kept list only proposes alternatives. The words as typed are always
//! queried live, and every alternative is matched against the current
//! documents, so an older list can narrow prefix and typo expansion but never
//! adds a result the current views lack.
use super::{Scope, Store, api, collection, views::views_id};
use crate::AppError;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Distinct filters whose vocabularies are kept, most recently loaded last.
const ENTRIES: usize = 4;
/// Words added since a vocabulary was read are not offered as alternatives,
/// and removed words are offered but match nothing, until it is read again.
/// A watcher certifies a new revision every minute or two, so a new revision
/// alone does not reread it; this bounds how long any change goes unseen.
pub(super) const MAX_AGE: Duration = Duration::from_secs(300);
/// How old a kept vocabulary a search may use while the reader is still
/// typing. Reading the words again takes about a second, which a keystroke
/// cannot afford, and an older list costs little: words indexed since it was
/// read get no prefix or typo alternatives while typing, though the words as
/// typed still match, and the next submitted search reads it again.
pub(super) const TYPING_MAX_AGE: Duration = Duration::from_hours(24);

/// A node's views state, as far as a kept vocabulary depends on it.
#[derive(Deserialize)]
struct Basis {
    node_id: String,
    #[serde(default)]
    certified: bool,
    #[serde(default)]
    input: Option<i64>,
    #[serde(default)]
    build: Option<crate::views::config::Build>,
    #[serde(default)]
    generation: Option<String>,
}

/// Which node, built how: a kept vocabulary is reused only while these match.
#[derive(Debug, PartialEq, Eq)]
struct Built {
    node_id: String,
    build: crate::views::config::Build,
    generation: String,
}

struct Entry {
    scope: String,
    nodes: Vec<Built>,
    /// When the read began, in Unix milliseconds.
    loaded: u64,
    terms: Arc<Vec<String>>,
}

impl Entry {
    fn fresh(&self, now: u64, max_age: Duration) -> bool {
        now.checked_sub(self.loaded)
            .is_some_and(|age| u128::from(age) < max_age.as_millis())
    }
}

#[derive(Default)]
struct Kept {
    entries: Vec<Entry>,
}

#[derive(Clone, Default)]
pub(super) struct Vocabulary(Arc<Mutex<Kept>>);

impl Vocabulary {
    fn get(
        &self,
        scope: &str,
        nodes: &[Built],
        now: u64,
        max_age: Duration,
    ) -> Option<Arc<Vec<String>>> {
        let kept = self.0.lock().ok()?;
        kept.entries
            .iter()
            .find(|entry| entry.scope == scope && entry.nodes == nodes && entry.fresh(now, max_age))
            .map(|entry| Arc::clone(&entry.terms))
    }

    fn put(&self, entry: Entry) {
        let Ok(mut kept) = self.0.lock() else {
            return;
        };
        kept.entries.retain(|kept| kept.scope != entry.scope);
        if kept.entries.len() == ENTRIES {
            kept.entries.remove(0);
        }
        kept.entries.push(entry);
    }

    fn discard(&self, scope: &str) {
        let Ok(mut kept) = self.0.lock() else {
            return;
        };
        kept.entries.retain(|entry| entry.scope != scope);
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

impl Store {
    /// Every distinct indexed word the filter admits, or a list of them read
    /// less than `max_age` ago (`MAX_AGE`, or `TYPING_MAX_AGE` while typing).
    pub(super) async fn vocabulary(
        &self,
        identity: &Scope,
        active: &BTreeSet<String>,
        filter: &api::Filter,
        max_age: Duration,
    ) -> Result<Arc<Vec<String>>, AppError> {
        // A kept list is dated from before its read began, never after.
        let started = now();
        let name = collection(&identity.group_id, false);
        let scope = format!(
            "{name}\n{}",
            serde_json::to_string(filter)
                .map_err(|_| AppError::internal("cannot encode vocabulary filter"))?
        );
        let Some(nodes) = self.certified(identity, active).await? else {
            // Its documents can change without notice: read the words for
            // this search alone, and read them again once it is certified.
            self.vocabulary.discard(&scope);
            return Ok(Arc::new(self.api.terms(&name, filter).await?));
        };
        if let Some(terms) = self.vocabulary.get(&scope, &nodes, started, max_age) {
            return Ok(terms);
        }
        let terms = Arc::new(self.api.terms(&name, filter).await?);
        self.vocabulary.put(Entry {
            scope,
            nodes,
            loaded: started,
            terms: Arc::clone(&terms),
        });
        Ok(terms)
    }

    /// None while any searched node is being rebuilt or has never been
    /// certified: its documents can change without notice, so nothing is kept.
    async fn certified(
        &self,
        identity: &Scope,
        active: &BTreeSet<String>,
    ) -> Result<Option<Vec<Built>>, AppError> {
        let ids = active.iter().map(|node| views_id(node)).collect::<Vec<_>>();
        let mut nodes = self
            .api
            .retrieve_fields::<Basis>(
                &collection(&identity.group_id, true),
                &ids,
                &["node_id", "certified", "input", "build", "generation"],
            )
            .await?
            .into_iter()
            .map(|point| point.payload)
            .collect::<Vec<_>>();
        nodes.sort_by(|a, b| a.node_id.cmp(&b.node_id));
        if nodes.len() != active.len() {
            return Ok(None);
        }
        Ok(nodes
            .into_iter()
            .zip(active)
            .map(|(node, id)| match node {
                Basis {
                    node_id,
                    certified: true,
                    input: Some(_),
                    build: Some(build),
                    generation: Some(generation),
                } if node_id == *id => Some(Built {
                    node_id,
                    build,
                    generation,
                }),
                _ => None,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, routing::post};
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};

    /// Views state for every node: certified for `revision` (negative: being
    /// rebuilt), built per message or with parents; and a counted word read.
    #[derive(Default)]
    struct Backend {
        revision: AtomicI64,
        parents: AtomicBool,
        reads: AtomicUsize,
    }

    impl Backend {
        fn reads(&self) -> usize {
            self.reads.load(Ordering::SeqCst)
        }
    }

    async fn serve(backend: &Arc<Backend>) -> String {
        let (views, words) = (Arc::clone(backend), Arc::clone(backend));
        let router = Router::new()
            .route(
                &format!("/collections/{}/points", collection("test", true)),
                post(move |Json(body): Json<serde_json::Value>| async move {
                    let revision = views.revision.load(Ordering::SeqCst);
                    let build = if views.parents.load(Ordering::SeqCst) {
                        serde_json::json!({"retrieval_unit": "parent-and-message"})
                    } else {
                        serde_json::json!({})
                    };
                    let points = ["node", "other"]
                        .into_iter()
                        .filter(|node| {
                            body["ids"]
                                .as_array()
                                .is_some_and(|ids| ids.iter().any(|id| *id == views_id(node)))
                        })
                        .map(|node| {
                            serde_json::json!({"id": views_id(node), "payload": {
                                "node_id": node,
                                "certified": revision >= 0,
                                "input": revision.abs(),
                                "build": build,
                                "generation": "unused",
                            }})
                        })
                        .collect::<Vec<_>>();
                    Json(serde_json::json!({"status": "ok", "result": points}))
                }),
            )
            .route(
                &format!("/collections/{}/facet", collection("test", false)),
                post(move || async move {
                    words.reads.fetch_add(1, Ordering::SeqCst);
                    r#"{"status":"ok","result":{"hits":[{"value":"bun","count":1}]}}"#
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        url
    }

    fn open(url: &str) -> Store {
        let mut store = Store::unavailable();
        store.api = api::Client::new(url, None, 64 * 1024).unwrap();
        store
    }

    async fn read(store: &Store, active: &[&str], filter: &api::Filter) -> Arc<Vec<String>> {
        let identity = Scope {
            group_id: "test".into(),
            node_id: "node".into(),
            generation: "unused".into(),
            dimensions: 4,
        };
        let active = active.iter().map(|node| (*node).to_owned()).collect();
        store
            .vocabulary(&identity, &active, filter, MAX_AGE)
            .await
            .unwrap()
    }

    async fn read_typing(store: &Store, filter: &api::Filter) -> Arc<Vec<String>> {
        let identity = Scope {
            group_id: "test".into(),
            node_id: "node".into(),
            generation: "unused".into(),
            dimensions: 4,
        };
        let active = BTreeSet::from(["node".to_owned()]);
        store
            .vocabulary(&identity, &active, filter, TYPING_MAX_AGE)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_typing_search_uses_an_older_list_that_a_full_search_rereads() {
        let backend = Arc::new(Backend::default());
        backend.revision.store(7, Ordering::SeqCst);
        let store = open(&serve(&backend).await);
        let all = api::Filter::default();
        read(&store, &["node"], &all).await;
        assert_eq!(backend.reads(), 1);

        // Ten minutes on, a keystroke still uses the kept list.
        age(&store, Duration::from_secs(600));
        assert_eq!(*read_typing(&store, &all).await, ["bun"]);
        assert_eq!(backend.reads(), 1);

        // A submitted search reads the words again, and a later keystroke
        // uses that newer list.
        read(&store, &["node"], &all).await;
        assert_eq!(backend.reads(), 2);
        read_typing(&store, &all).await;
        assert_eq!(backend.reads(), 2);

        // Another filter keeps its own list alongside the aged typing list.
        age(&store, Duration::from_secs(600));
        let mut narrowed = all.clone();
        narrowed
            .must
            .push(api::matches("tokens", vec!["bun".into()]));
        read(&store, &["node"], &narrowed).await;
        assert_eq!(backend.reads(), 3);
        read_typing(&store, &all).await;
        assert_eq!(backend.reads(), 3);

        // A list past the typing bound is never used.
        age(&store, TYPING_MAX_AGE);
        read_typing(&store, &all).await;
        assert_eq!(backend.reads(), 4);
    }

    fn age(store: &Store, elapsed: Duration) {
        for entry in &mut store.vocabulary.0.lock().unwrap().entries {
            entry.loaded -= u64::try_from(elapsed.as_millis()).unwrap();
        }
    }

    #[tokio::test]
    async fn vocabulary_is_kept_across_revisions_until_it_ages() {
        let backend = Arc::new(Backend::default());
        backend.revision.store(7, Ordering::SeqCst);
        let store = open(&serve(&backend).await);
        let all = api::Filter::default();
        assert_eq!(*read(&store, &["node"], &all).await, ["bun"]);
        // The watcher certifies a later revision; the kept words still serve.
        backend.revision.store(8, Ordering::SeqCst);
        assert_eq!(*read(&store, &["node"], &all).await, ["bun"]);
        assert_eq!(backend.reads(), 1);

        age(&store, MAX_AGE);
        read(&store, &["node"], &all).await;
        read(&store, &["node"], &all).await;
        assert_eq!(backend.reads(), 2);
    }

    #[tokio::test]
    async fn vocabulary_is_reread_when_filter_nodes_settings_or_certification_change() {
        let backend = Arc::new(Backend::default());
        backend.revision.store(7, Ordering::SeqCst);
        let store = open(&serve(&backend).await);
        let all = api::Filter::default();
        read(&store, &["node"], &all).await;
        assert_eq!(backend.reads(), 1);

        // Another filter admits other documents, so it has its own words.
        let mut narrowed = all.clone();
        narrowed
            .must
            .push(api::matches("tokens", vec!["bun".into()]));
        read(&store, &["node"], &narrowed).await;
        assert_eq!(backend.reads(), 2);

        // Another node contributes its own words, and the list for one node
        // set never serves another.
        read(&store, &["node", "other"], &all).await;
        read(&store, &["node", "other"], &all).await;
        assert_eq!(backend.reads(), 3);
        read(&store, &["node"], &all).await;
        read(&store, &["node"], &all).await;
        assert_eq!(backend.reads(), 4);

        // Documents built another way hold other words.
        backend.parents.store(true, Ordering::SeqCst);
        read(&store, &["node"], &all).await;
        read(&store, &["node"], &all).await;
        assert_eq!(backend.reads(), 5);

        // Nothing is kept or reused while the node is being rebuilt, and what
        // was kept before is read again once it is certified.
        backend.revision.store(-8, Ordering::SeqCst);
        read(&store, &["node"], &all).await;
        read(&store, &["node"], &all).await;
        assert_eq!(backend.reads(), 7);
        backend.revision.store(8, Ordering::SeqCst);
        read(&store, &["node"], &all).await;
        read(&store, &["node"], &all).await;
        assert_eq!(backend.reads(), 8);
    }
}
