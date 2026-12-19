//! Per-node views state and in-place document synchronization. No staging versions:
//! canonical history in PostgreSQL is authoritative and any lost or partial views are replayed.
use super::{
    AppError, Document, PointKind, Scope, SearchUnit, Store, api, collection, document_id, failure,
    point_id, tokens,
};
use crate::ingest::revision::State;
use crate::views::documents::{ChatRecord, MessageRecord, SearchMessage};
use serde::{Deserialize, Serialize};
mod reuse;
pub use reuse::Expected;

/// What one node's views currently reflects. `history` is set only after every
/// chat of that history revision has documents built with this recipe; a local
/// pass whose inference failed sets it with some documents lacking vectors,
/// which `certified` and each chat's evidence then record.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NodeViews {
    kind: PointKind,
    pub node_id: String,
    pub build: crate::views::config::Build,
    pub generation: String,
    /// Stored in Qdrant under the key it was first written with, so views
    /// written before Mash stopped calling history "silver" stay current.
    #[serde(rename = "silver")]
    pub history: Option<State>,
    /// The last completed synchronization covered every chat with complete
    /// documents. Searches keep serving it while a later synchronization runs.
    #[serde(default)]
    pub certified: bool,
    /// History revision these chats were built from. Certification only claims a
    /// head equal to it, so views never report the current head while serving a
    /// different revision's content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<i64>,
    pub projections: super::Projections,
}

impl NodeViews {
    pub fn empty(store: &Store, identity: &Scope) -> Self {
        Self {
            kind: PointKind::Views,
            node_id: identity.node_id.clone(),
            build: store.build.clone(),
            generation: identity.generation.clone(),
            history: None,
            certified: false,
            input: None,
            projections: super::Projections::default(),
        }
    }

    /// Built with this group's recipe and model space.
    pub fn compatible(&self, store: &Store, identity: &Scope) -> bool {
        self.build == store.build && self.generation == identity.generation
    }

    /// Every chat of exactly this history revision has its documents, so word
    /// search is current. A failed inference can leave some without vectors.
    pub fn words_current(&self, store: &Store, identity: &Scope, history: Option<&State>) -> bool {
        self.compatible(store, identity) && history.is_some() && self.history.as_ref() == history
    }

    /// Complete for exactly this history revision, vectors included.
    pub fn current(&self, store: &Store, identity: &Scope, history: Option<&State>) -> bool {
        self.certified
            && self.words_current(store, identity, history)
            && self.projections.complete()
    }

    /// Dense retrieval may use this node's documents.
    pub fn searchable(&self, store: &Store, identity: &Scope) -> bool {
        self.compatible(store, identity) && self.certified
    }

    pub fn embeddings(&self) -> u64 {
        self.projections
            .chats()
            .map(|(_, evidence)| evidence.embeddings)
            .sum()
    }

    pub fn stored_vectors(&self) -> u64 {
        self.projections.embeddings()
    }
}

pub(super) fn views_id(node: &str) -> String {
    point_id(&["node-views", node])
}

impl Store {
    pub async fn node_views(&self, identity: &Scope) -> Result<Option<NodeViews>, AppError> {
        let id = views_id(&identity.node_id);
        let mut points = self
            .api
            .retrieve::<NodeViews>(
                &collection(&identity.group_id, true),
                std::slice::from_ref(&id),
            )
            .await?;
        let views = points.pop().map(|point| point.payload);
        if views.as_ref().is_some_and(|views| {
            views.kind != PointKind::Views || views.node_id != identity.node_id
        }) {
            return Err(failure());
        }
        Ok(views)
    }

    pub async fn put_node_views(
        &self,
        identity: &Scope,
        views: &NodeViews,
    ) -> Result<(), AppError> {
        self.put_node_views_with_wait(identity, views, true).await
    }

    pub async fn put_node_views_unwaited(
        &self,
        identity: &Scope,
        views: &NodeViews,
    ) -> Result<(), AppError> {
        self.put_node_views_with_wait(identity, views, false).await
    }

    async fn put_node_views_with_wait(
        &self,
        identity: &Scope,
        views: &NodeViews,
        wait: bool,
    ) -> Result<(), AppError> {
        self.api
            .upsert_with_wait(
                &collection(&identity.group_id, true),
                &api::Upsert {
                    points: vec![api::Point {
                        id: views_id(&identity.node_id),
                        vector: api::Vectors::default(),
                        payload: views,
                    }],
                },
                wait,
            )
            .await
    }

    /// Delete stale documents for a bounded window, matching each chat only
    /// against its own current anchors.
    pub async fn retain_documents(
        &self,
        identity: &Scope,
        chats: impl IntoIterator<Item = (String, Vec<String>)>,
    ) -> Result<(), AppError> {
        let should = chats
            .into_iter()
            .map(|(chat, anchors)| {
                let mut filter = api::Filter {
                    must: vec![api::matches("chat_id", vec![chat])],
                    ..api::Filter::default()
                };
                if !anchors.is_empty() {
                    filter.must_not.push(api::matches("unit.anchor", anchors));
                }
                api::Condition::Nested(filter)
            })
            .collect::<Vec<_>>();
        if should.is_empty() {
            return Ok(());
        }
        let filter = api::Filter {
            must: vec![api::matches("node_id", vec![identity.node_id.clone()])],
            should,
            ..api::Filter::default()
        };
        self.api
            .delete_filtered(&collection(&identity.group_id, false), filter)
            .await
    }

    /// Delete these messages' documents from one chat, leaving the others.
    pub async fn remove_documents(
        &self,
        identity: &Scope,
        chat: &str,
        messages: Vec<String>,
    ) -> Result<(), AppError> {
        if messages.is_empty() {
            return Ok(());
        }
        let filter = api::Filter {
            must: vec![
                api::matches("node_id", vec![identity.node_id.clone()]),
                api::matches("chat_id", vec![chat.to_owned()]),
                api::matches("unit.anchor", messages),
            ],
            ..api::Filter::default()
        };
        self.api
            .delete_filtered(&collection(&identity.group_id, false), filter)
            .await
    }

    /// Reconcile native deletions even when previous request metadata was lost.
    pub async fn retain_node_chats(
        &self,
        identity: &Scope,
        current: Vec<String>,
    ) -> Result<(), AppError> {
        self.retain_node_chats_with_wait(identity, current, true)
            .await
    }

    pub async fn retain_node_chats_unwaited(
        &self,
        identity: &Scope,
        current: Vec<String>,
    ) -> Result<(), AppError> {
        self.retain_node_chats_with_wait(identity, current, false)
            .await
    }

    async fn retain_node_chats_with_wait(
        &self,
        identity: &Scope,
        current: Vec<String>,
        wait: bool,
    ) -> Result<(), AppError> {
        let mut filter = api::Filter {
            must: vec![api::matches("node_id", vec![identity.node_id.clone()])],
            ..api::Filter::default()
        };
        if !current.is_empty() {
            filter.must_not.push(api::matches("chat_id", current));
        }
        self.api
            .delete_filtered_with_wait(&collection(&identity.group_id, false), filter, wait)
            .await
    }

    /// Delete all documents of one node, for a complete replay.
    pub async fn delete_node_documents(&self, identity: &Scope) -> Result<(), AppError> {
        self.delete_node_documents_with_wait(identity, true).await
    }

    pub async fn delete_node_documents_unwaited(&self, identity: &Scope) -> Result<(), AppError> {
        self.delete_node_documents_with_wait(identity, false).await
    }

    async fn delete_node_documents_with_wait(
        &self,
        identity: &Scope,
        wait: bool,
    ) -> Result<(), AppError> {
        self.api
            .delete_filtered_with_wait(
                &collection(&identity.group_id, false),
                api::Filter {
                    must: vec![api::matches("node_id", vec![identity.node_id.clone()])],
                    ..api::Filter::default()
                },
                wait,
            )
            .await
    }

    /// Check health and exercise retrieval after awaited document writes.
    pub async fn settle(&self, identity: &Scope) -> Result<(), AppError> {
        let name = collection(&identity.group_id, false);
        self.api.check_search_health(&name).await?;
        if self.build.dense_enabled() {
            let configuration = self.active_configuration(identity).await?;
            self.api
                .warm_search(
                    &name,
                    self.dense_name(identity),
                    identity.dimensions,
                    std::slice::from_ref(&identity.node_id),
                    configuration.vector_search,
                )
                .await?;
        }
        Ok(())
    }

    /// Defer HNSW construction while a bulk index is staging documents.
    pub async fn begin_bulk(&self, identity: &Scope) -> Result<(), AppError> {
        if !self.build.dense_enabled() {
            return Ok(());
        }
        self.api
            .begin_bulk(&collection(&identity.group_id, false))
            .await
    }

    /// Lower the threshold after all writes, scheduling one graph build.
    /// Exact-only local views do not need a graph at all.
    pub async fn end_bulk(&self, identity: &Scope) -> Result<(), AppError> {
        if !self.build.dense_enabled()
            || !matches!(self.vector_index, super::VectorIndex::Hnsw { .. })
        {
            return Ok(());
        }
        self.api
            .end_bulk(&collection(&identity.group_id, false))
            .await
    }
}

/// Buffered views documents for one node; `finish` sends the remainder.
pub struct Documents {
    name: String,
    batch: api::StagingBatch,
}

impl Documents {
    /// A writer that fills whole Qdrant requests across chats.
    pub fn new(identity: &Scope) -> Self {
        Self {
            name: collection(&identity.group_id, false),
            batch: api::StagingBatch::default(),
        }
    }

    /// Let a bulk caller queue unwaited writes; the final state point is awaited.
    pub fn with_wait(mut self, wait: bool) -> Self {
        self.batch.set_wait(wait);
        self
    }

    /// Queue one message's document; returns 1 when it carries an embedding.
    pub async fn push(
        &mut self,
        store: &Store,
        identity: &Scope,
        chat: &ChatRecord,
        message: MessageRecord,
    ) -> Result<u64, AppError> {
        self.push_native(store, identity, chat, message.into(), None)
            .await
    }

    pub async fn push_native(
        &mut self,
        store: &Store,
        identity: &Scope,
        chat: &ChatRecord,
        message: SearchMessage,
        embedding_fingerprint: Option<String>,
    ) -> Result<u64, AppError> {
        if message.chat_id != chat.id {
            return Err(failure());
        }
        // Canonical context remains in canonical history. An empty projection contributes
        // neither lexical nor dense evidence and needs no search document.
        // Coordinators reconcile the nonempty IDs to remove formerly visible rows.
        if message.projection.is_empty() {
            return Ok(0);
        }
        let words = tokens(&message.projection);
        let embedded = u64::from(message.vector.is_some());
        let vector = api::Vectors {
            dense: message
                .vector
                .clone()
                .map(|v| (store.dense_name(identity).into(), v)),
        };
        self.push_point(
            store,
            api::Point {
                id: document_id(&identity.node_id, &message.id),
                vector,
                payload: Document {
                    node_id: identity.node_id.clone(),
                    provider: chat.provider,
                    exporter: chat.provider.exporter(&chat.id).map(str::to_owned),
                    role: message.role,
                    chat_id: chat.id.clone(),
                    project: chat.project.clone(),
                    repository: chat.repository.clone(),
                    created_at: message.created_at,
                    tokens: words,
                    unit: SearchUnit {
                        anchor: message.id,
                        text: message.projection.clone(),
                        // Older servers still require the duplicate field when reading this index.
                        content: Some(message.projection),
                        sequence: message.ordinal,
                        title: None,
                        enrichment: None,
                        chat_created_at: None,
                        chat_updated_at: None,
                        generation: message.generation,
                    },
                    vector: message.vector,
                    embedding_fingerprint,
                },
            },
        )
        .await?;
        Ok(embedded)
    }

    /// All source projections share the same bounded, completion-checked writer.
    async fn push_point<P: Serialize>(
        &mut self,
        store: &Store,
        point: api::Point<P>,
    ) -> Result<(), AppError> {
        self.batch.push(&store.api, &self.name, point).await
    }

    pub async fn finish(mut self, store: &Store) -> Result<(), AppError> {
        self.flush(store).await
    }

    pub async fn flush(&mut self, store: &Store) -> Result<(), AppError> {
        self.batch.flush(&store.api, &self.name).await
    }
}
