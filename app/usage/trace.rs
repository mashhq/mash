//! What only the core knows about a call, noted for the usage log: the
//! operation that served it and how long that took, the index and settings
//! it ran against, and for a search the policy it resolved, its stages and
//! each result's scores.
//!
//! The surface that records a call opens a [`Trace`] around it; the core
//! fills the trace when one is open and does nothing otherwise. Nothing here
//! holds chat text: scores, counts, names and timings only.
use std::future::Future;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::config::{Embeddings, Reranking, ResolvedConfig};
use crate::core::SearchResponse;
use crate::search_results::Results;
use crate::views::diagnostics::{Diagnostics, SearchMode};

/// What the core noted about one call; the log's `details` column.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Details {
    /// The core operation that served the call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<&'static str>,
    /// Time inside the core: without the surface's parsing and printing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<IndexState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Settings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<Searched>,
    /// This machine's name; a column of its own in the log.
    #[serde(skip)]
    pub node: Option<String>,
    /// Each result's scores, in rank order; columns of the result rows.
    #[serde(skip)]
    pub ranked: Vec<Ranked>,
}

/// The local index as the call found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct IndexState {
    /// Silver's revision, which every committed change advances.
    pub silver_revision: i64,
    pub chats: i64,
}

/// The settings that decide how a search is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Settings {
    pub embeddings: &'static str,
    pub reranking: &'static str,
    /// Whether the index holds vectors, so search by meaning is possible.
    pub dense: bool,
    /// Whether a shared index is configured.
    pub shared: bool,
}

/// How a search was answered: its outcome, and the policy and stage
/// timings that `--diagnostics` reports, kept for every search.
#[derive(Debug, Clone, Serialize)]
pub struct Searched {
    pub mode: SearchMode,
    /// Whether the answer includes the shared index.
    pub shared: bool,
    pub shared_failed: bool,
    pub freshness_warnings: usize,
    /// Whether the answer explained why it may be incomplete.
    pub notice: bool,
    /// Where the next page starts, when there is one.
    pub next_offset: Option<usize>,
    #[serde(flatten)]
    pub diagnostics: Option<Diagnostics>,
}

/// One result's scores. A chat carries its own score and its best match's.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ranked {
    pub kind: &'static str,
    pub id: String,
    pub score: Option<f64>,
    pub fusion_score: Option<f64>,
    pub rerank_score: Option<f64>,
    pub lexical_score: Option<f64>,
    pub semantic_score: Option<f64>,
    /// Whether the query's words were found in the result.
    pub lexical_match: bool,
    /// How many excerpts a chat result carries.
    pub matches: Option<u64>,
}

/// An open note-taker for one call.
#[derive(Debug, Clone, Default)]
pub struct Trace(Arc<Mutex<Details>>);

tokio::task_local! { static ACTIVE: Trace; }

impl Trace {
    /// The trace open around the running call, if a surface opened one.
    #[must_use]
    pub fn current() -> Option<Self> {
        ACTIVE.try_with(Clone::clone).ok()
    }

    /// Run `work` with this trace open.
    pub async fn scope<F: Future>(&self, work: F) -> F::Output {
        ACTIVE.scope(self.clone(), work).await
    }

    /// Run blocking `work`, and the runtime it drives on this thread, with
    /// this trace open.
    pub fn sync_scope<T>(&self, work: impl FnOnce() -> T) -> T {
        ACTIVE.sync_scope(self.clone(), work)
    }

    /// `work` with the caller's trace kept open inside it, for work moved
    /// to a task of its own.
    pub fn carried<F: Future>(work: F) -> impl Future<Output = F::Output> {
        let trace = Self::current();
        async move {
            match trace {
                Some(trace) => trace.scope(work).await,
                None => work.await,
            }
        }
    }

    pub(crate) fn note(&self, change: impl FnOnce(&mut Details)) {
        if let Ok(mut details) = self.0.lock() {
            change(&mut details);
        }
    }

    /// What was noted, leaving the trace empty.
    #[must_use]
    pub fn take(&self) -> Details {
        self.0.lock().map_or_else(
            |_| Details::default(),
            |mut details| std::mem::take(&mut *details),
        )
    }
}

/// The machine's name: its node ID in a shared index, or else its host name.
pub(crate) fn node(configuration: &ResolvedConfig) -> Option<String> {
    configuration
        .shared
        .as_ref()
        .map_or_else(crate::views::qdrant::ownership::host_name, |shared| {
            Some(shared.node_id.clone())
        })
}

pub(crate) fn settings(configuration: &ResolvedConfig) -> Settings {
    Settings {
        embeddings: match configuration.embeddings {
            Embeddings::Local { .. } => "local",
            Embeddings::Remote { .. } => "remote",
        },
        reranking: match configuration.reranking {
            Reranking::Local { accelerated: true } => "local-accelerated",
            Reranking::Local { accelerated: false } => "local",
            Reranking::Remote { .. } => "remote",
        },
        dense: configuration.views.build.dense_enabled(),
        shared: configuration.shared.is_some(),
    }
}

/// Silver's revision and chat count, read without waiting on a writer; `None`
/// when there is no index yet or it cannot be read just now.
pub(crate) fn index_state(database: &Path) -> Option<IndexState> {
    use rusqlite::OpenFlags;
    if !database.is_file() {
        return None;
    }
    let connection =
        rusqlite::Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    connection
        .query_row(
            "SELECT (SELECT revision FROM silver_state WHERE singleton=1),
                    (SELECT COUNT(*) FROM chats)",
            [],
            |row| {
                Ok(IndexState {
                    silver_revision: row.get(0)?,
                    chats: row.get(1)?,
                })
            },
        )
        .ok()
}

/// What a search answered, with `diagnostics` as the core completed them.
pub(crate) fn searched(response: &SearchResponse, diagnostics: Option<Diagnostics>) -> Searched {
    Searched {
        mode: response.realized_mode,
        shared: response.shared,
        shared_failed: response.shared_error.is_some(),
        freshness_warnings: response.freshness_warnings.len(),
        notice: response.notice.is_some(),
        next_offset: response.next_offset,
        diagnostics,
    }
}

/// Each result's scores, in the order the answer lists them.
pub(crate) fn ranked(results: &Results) -> Vec<Ranked> {
    match results {
        Results::Chats(chats) => chats
            .iter()
            .map(|chat| {
                let best = chat.matches.first();
                Ranked {
                    kind: "chat",
                    id: chat.chat_id.clone(),
                    score: Some(f64::from(chat.score)),
                    fusion_score: best.map(|best| f64::from(best.fusion_score)),
                    rerank_score: best.and_then(|best| best.rerank_score).map(f64::from),
                    lexical_score: None,
                    semantic_score: None,
                    lexical_match: chat.matches.iter().any(|hit| hit.lexical_match.is_some()),
                    matches: u64::try_from(chat.matches.len()).ok(),
                }
            })
            .collect(),
        // The log lists a message result by its chat, once per chat.
        Results::Messages(messages) => messages
            .iter()
            .map(|hit| Ranked {
                kind: "chat",
                id: hit.chat_id.clone(),
                score: None,
                fusion_score: Some(f64::from(hit.fusion_score)),
                rerank_score: hit.rerank_score.map(f64::from),
                lexical_score: hit.lexical_score,
                semantic_score: hit.semantic_score.map(f64::from),
                lexical_match: hit.lexical_match.is_some(),
                matches: None,
            })
            .collect(),
    }
}
