use crate::AppError;
use crate::history::HistoryStore;
use crate::shared::protocol::{self, ChatRecord, MessageRecord};
use crate::store::Store as Server;
use crate::views::qdrant::*;
use crate::views::scope::Scope;
use mash_ingest::ingestion::{Command, Upload};
use serde::{Deserialize, Serialize};
mod annotation_chapters;
mod certification;
mod chapters;
mod exact;
mod ingestion;
use ingestion::ingest;
mod memory;
mod ownership;
mod physical;
mod readiness;
mod recipe;
mod recovery;
mod retries;
mod reuse;
mod search_chapters;
mod upgrade;

/// One disposable PostgreSQL group and its Qdrant views collections.
struct Fixture {
    store: Store,
    server: Server,
    history: HistoryStore,
    models: crate::semantic::test_embeddings::Fixture,
    identity: Scope,
    url: String,
    grpc_url: String,
}
impl Fixture {
    async fn new(index: VectorIndex) -> Self {
        Self::with_memory(index, MemoryTier::Cached).await
    }

    async fn with_memory(index: VectorIndex, memory: MemoryTier) -> Self {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).unwrap();
        let group = format!("qdrant-test-{}", hex::encode(random));
        let url = mash_model::test_support::qdrant::endpoints().url.clone();
        let grpc_url = mash_model::test_support::qdrant::endpoints()
            .grpc_url()
            .to_owned();
        let identity = Scope {
            group_id: group.clone(),
            node_id: "node".into(),
            generation: "fixture:test:4".to_owned(),
            dimensions: 4,
        };
        let store = Store::connect(
            (&url, &grpc_url),
            None,
            &[group],
            4,
            64 * 1024 * 1024,
            index,
            memory.into(),
        )
        .await
        .unwrap();
        store.select_views(&identity, false).await.unwrap();
        let history = HistoryStore::open(
            &std::env::var("MASH_TEST_POSTGRES_URL").expect("disposable PostgreSQL URL"),
        )
        .await
        .unwrap();
        history.admit(&identity).await.unwrap();
        let models = crate::semantic::test_embeddings::Fixture::new(4);
        Self {
            server: Server::new(
                history.clone(),
                store.clone(),
                64 * 1024 * 1024,
                std::slice::from_ref(&identity),
            )
            .with_models(models.path().to_owned()),
            store,
            history,
            models,
            identity,
            url,
            grpc_url,
        }
    }

    /// A service process over the same history with a separately configured views handle.
    fn serve(&self, views: Store) -> Server {
        Server::new(
            self.history.clone(),
            views,
            64 * 1024 * 1024,
            std::slice::from_ref(&self.identity),
        )
        .with_models(self.models.path().to_owned())
    }

    async fn reopen(&self, index: VectorIndex, memory: MemoryTier) -> Result<Server, AppError> {
        let views = Store::connect(
            (&self.url, &self.grpc_url),
            None,
            std::slice::from_ref(&self.identity.group_id),
            self.identity.dimensions,
            64 * 1024 * 1024,
            index,
            memory.into(),
        )
        .await?;
        views.select_views(&self.identity, false).await?;
        Ok(self.serve(views))
    }

    /// Compare every retained canonical chat, message and tombstone.
    async fn retained(&self) -> Vec<u8> {
        let chats = self.history.chats(&self.identity).await.unwrap();
        let mut messages = Vec::new();
        for chat in &chats {
            messages.extend(
                self.history
                    .chat_messages(&self.identity, &chat.id)
                    .await
                    .unwrap(),
            );
        }
        let tombstones = self.history.tombstones(&self.identity).await.unwrap();
        serde_json::to_vec(&(chats, messages, tombstones)).unwrap()
    }

    async fn cleanup(&self) {
        self.drop_views().await;
        for node in self.history.nodes(&self.identity.group_id).await.unwrap() {
            let identity = Scope {
                node_id: node,
                ..self.identity.clone()
            };
            self.history.retire(&identity).await.unwrap();
        }
    }

    async fn drop_views(&self) {
        for meta in [false, true] {
            reqwest::Client::new()
                .delete(format!(
                    "{}/collections/{}",
                    self.url,
                    collection(&self.identity.group_id, meta)
                ))
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap();
        }
    }

    fn chat() -> ChatRecord {
        ChatRecord {
            delivery: None,
            enrichment: None,
            id: "thread".into(),
            provider: crate::provider::Provider::Codex,
            title: Some("Needle".into()),
            project: Some("project".into()),
            repository: Some("repo".into()),
            created_at: Some(1000),
            updated_at: Some(2000),
            subagent: None,
            started: mash_model::chat_start::ChatStart::default(),
        }
    }

    fn messages(&self, marker: &str) -> Vec<MessageRecord> {
        (0..2)
            .map(|i| MessageRecord {
                source: None,
                attachments: Vec::new(),
                id: format!("message-{i}"),
                chat_id: "thread".into(),
                ordinal: i,
                context: crate::message_context::MessageContext::Linear,
                role: crate::role::Role::User,
                content: format!("needle canonical {marker}"),
                projection: format!("needle {marker}"),
                created_at: Some(1000 + i * 1000),
                generation: Some(self.identity.generation.clone()),
                vector: Some(vec![127.0, 0.0, 0.0, 0.0]),
                tools: crate::tools::Activity::default(),
                origin: mash_model::message_origin::MessageOrigin::Person,
            })
            .collect()
    }

    fn uploads(&self, revision: u64, marker: &str) -> Vec<Upload> {
        ingestion::source_uploads(
            (revision - 1) * 5 + 1,
            &format!("scan-{revision}"),
            Self::chat(),
            &self.messages(marker),
        )
    }

    fn query(&self) -> protocol::Search {
        let mut vector = vec![0.0; self.identity.dimensions];
        vector[0] = 127.0;
        protocol::Search {
            intent: crate::views::exact::Intent::RelatedDiscussion,
            match_mode: crate::views::matching::Mode::Strict,
            vector_policy: None,
            unit: crate::search_results::SearchUnit::Messages,
            query: "needle".into(),
            generation: self.identity.generation.clone(),
            vector,
            provider: None,
            days: None,
            exclude_self: false,
            filter: None,
        }
    }

    async fn search(&self) -> protocol::Candidates {
        self.server
            .search(&self.identity, self.query())
            .await
            .unwrap()
    }
}

#[test]
fn document_ids_are_stable_and_scoped_to_their_node() {
    assert_eq!(
        document_id("node", "message"),
        document_id("node", "message")
    );
    assert_ne!(
        document_id("node", "message"),
        document_id("other", "message")
    );
}
