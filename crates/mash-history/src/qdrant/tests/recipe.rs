//! Service-owned recipe activation and replay preserve canonical PostgreSQL history.
use super::*;
use crate::views::readiness::{Artifacts, State};

fn titled() -> crate::views::config::Build {
    crate::views::config::Build {
        embedding_text: crate::views::config::EmbeddingText::TitleAndDialogue,
        ..Default::default()
    }
}

fn exact(fixture: &Fixture) -> protocol::Search {
    let mut query = fixture.query();
    query.intent = crate::views::exact::Intent::ExactMention;
    query.vector.clear();
    query.generation.clear();
    query
}

#[tokio::test]
async fn qdrant_forget_advances_canonical_certificate_and_removes_search_hits() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "recipe"),
    )
    .await
    .unwrap();
    let before = fixture.server.freshness(&fixture.identity).await.unwrap();
    assert!(
        before.nodes[0]
            .source_silver
            .as_ref()
            .unwrap()
            .is_complete()
    );
    fixture
        .server
        .forget(&fixture.identity, ingestion::forget())
        .await
        .unwrap();
    let after = fixture.server.freshness(&fixture.identity).await.unwrap();
    assert_ne!(
        before.nodes[0].silver_revision,
        after.nodes[0].silver_revision
    );
    assert_eq!(after.nodes[0].revision, 2);
    assert_eq!(after.nodes[0].source_silver.as_ref().unwrap().revision, 2);
    assert!(fixture.search().await.documents.is_empty());
    assert_eq!(
        fixture
            .history
            .counts(&fixture.identity)
            .await
            .unwrap()
            .messages,
        0
    );
    fixture.cleanup().await;
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one dimension activation and rollback sequence verifies preserved history across memory policies"
)]
async fn qdrant_dimension_switch_preserves_history_and_requires_server_replay() {
    for memory in [MemoryTier::Cached, MemoryTier::Cold, MemoryTier::Durable] {
        let fixture = Fixture::with_memory(VectorIndex::default(), memory).await;
        ingest(
            &fixture.server,
            &fixture.identity,
            fixture.uploads(1, "recipe"),
        )
        .await
        .unwrap();
        let retained = fixture.retained().await;
        let original = fixture.server.state(&fixture.identity).await.unwrap();
        if memory == MemoryTier::Cold {
            // Resume setup after termination between field creation and placement.
            reqwest::Client::new()
                .put(format!(
                    "{}/collections/{}/vectors/dense_8?wait=true",
                    fixture.url,
                    collection(&fixture.identity.group_id, false),
                ))
                .json(&serde_json::json!({"dense":{"size":8,"distance":"Cosine"}}))
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap();
        }
        let wide = Store::connect(
            (&fixture.url, &fixture.grpc_url),
            None,
            std::slice::from_ref(&fixture.identity.group_id),
            8,
            64 * 1024 * 1024,
            VectorIndex::default(),
            memory.into(),
        )
        .await
        .unwrap();
        let next = Scope {
            dimensions: 8,
            generation: "fixture:alternate-test:8".into(),
            ..fixture.identity.clone()
        };
        assert!(wide.select_views(&next, false).await.is_err());
        assert_eq!(fixture.search().await.semantic.len(), 2);
        wide.select_views(&next, true).await.unwrap();
        let switched = fixture.serve(wide);
        let freshness = switched.freshness(&next).await.unwrap();
        assert_eq!(
            freshness.nodes[0].artifacts,
            Some(Artifacts {
                metadata: State::Ready,
                lexical: State::Ready,
                dense: State::Stale,
            })
        );
        assert!(
            fixture
                .server
                .search(&fixture.identity, fixture.query())
                .await
                .is_err()
        );
        assert!(
            ingest(
                &fixture.server,
                &fixture.identity,
                fixture.uploads(1, "recipe")
            )
            .await
            .is_err()
        );
        assert_eq!(
            switched
                .search(&next, exact(&fixture))
                .await
                .unwrap()
                .lexical
                .len(),
            2
        );
        let mut query = fixture.query();
        query.generation.clone_from(&next.generation);
        query.vector.resize(8, 0.0);
        assert!(switched.search(&next, query.clone()).await.is_err());
        let models = crate::semantic::test_embeddings::Fixture::new(8);
        switched.replay(&next, models.path()).await.unwrap();
        assert_eq!(
            switched.search(&next, query).await.unwrap().semantic.len(),
            2
        );
        let after = switched.state(&next).await.unwrap();
        assert_eq!(after.revision, original.revision);
        assert_eq!(after.silver_revision, original.silver_revision);
        assert_eq!(after.source_silver, original.source_silver);
        assert_eq!(fixture.retained().await, retained);
        fixture
            .store
            .select_views(&fixture.identity, true)
            .await
            .unwrap();
        assert!(
            fixture
                .server
                .search(&fixture.identity, fixture.query())
                .await
                .is_err()
        );
        fixture
            .server
            .replay(&fixture.identity, fixture.models.path())
            .await
            .unwrap();
        assert_eq!(fixture.search().await.semantic.len(), 2);
        assert_eq!(fixture.retained().await, retained);
        fixture.cleanup().await;
    }
}

#[tokio::test]
async fn qdrant_artifact_switch_rebuilds_server_vectors_without_changing_history() {
    use crate::views::config::{Build, Representations};
    let fixture = Fixture::new(VectorIndex::default()).await;
    let mut messages = fixture.messages("recipe");
    messages[1].role = crate::role::Role::Assistant;
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(1, "scan", Fixture::chat(), &messages),
    )
    .await
    .unwrap();
    let retained = fixture.retained().await;
    let original = fixture.server.state(&fixture.identity).await.unwrap();
    for recipe in [
        Build {
            representations: Representations::LexicalOnly,
            ..Default::default()
        },
        Build::default(),
        Build {
            text_preparation: crate::views::config::TextPreparation::CollapseWhitespace,
            ..Default::default()
        },
        Build {
            dense_content: crate::views::config::DenseContent::UserMessages,
            ..Default::default()
        },
        Build {
            retrieval_unit: crate::views::config::RetrievalUnit::ParentAndMessage,
            ..Default::default()
        },
        Build::default(),
    ] {
        let views = fixture.store.clone().with_build(recipe.clone());
        views.select_views(&fixture.identity, true).await.unwrap();
        let server = fixture.serve(views);
        let replayed = server
            .replay(&fixture.identity, fixture.models.path())
            .await
            .unwrap();
        let expected = if !recipe.dense_enabled() {
            0
        } else if recipe.users_only() {
            1
        } else {
            2
        };
        assert_eq!(replayed.embeddings, expected);
        assert_eq!(fixture.retained().await, retained);
        let freshness = server.freshness(&fixture.identity).await.unwrap();
        assert_eq!(freshness.group_views.as_ref().unwrap().build, recipe);
        assert!(freshness.nodes[0].views_current);
        assert_eq!(freshness.nodes[0].source_silver, original.source_silver);
        assert_eq!(
            freshness.nodes[0].artifacts,
            Some(Artifacts {
                metadata: State::Ready,
                lexical: State::Ready,
                dense: if recipe.dense_enabled() {
                    State::Ready
                } else {
                    State::Disabled
                },
            })
        );
        assert_eq!(
            server
                .search(&fixture.identity, exact(&fixture))
                .await
                .unwrap()
                .lexical
                .len(),
            2
        );
        assert_eq!(
            server
                .search(&fixture.identity, fixture.query())
                .await
                .is_ok(),
            recipe.dense_enabled()
        );
    }
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_recipe_switch_fences_old_writers_and_rebuilds_all_retained_chats() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "recipe"),
    )
    .await
    .unwrap();
    let mut chat = Fixture::chat();
    chat.id = "other".into();
    let mut messages = fixture.messages("other recipe");
    for message in &mut messages {
        message.id = format!("other-{}", message.id);
        message.chat_id.clone_from(&chat.id);
    }
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(6, "other-scan", chat, &messages),
    )
    .await
    .unwrap();
    let retained = fixture.retained().await;
    let before = fixture.server.state(&fixture.identity).await.unwrap();
    let views = fixture.store.clone().with_build(titled());
    views.select_views(&fixture.identity, true).await.unwrap();
    let server = fixture.serve(views);
    assert!(
        ingest(
            &fixture.server,
            &fixture.identity,
            fixture.uploads(1, "recipe")
        )
        .await
        .is_err()
    );
    for policy in [None, Some(VectorIndex::Hnsw { ef_runtime: 80 })] {
        let mut query = fixture.query();
        query.vector_policy = policy;
        assert!(server.search(&fixture.identity, query).await.is_err());
    }
    // A durable retry causes the service to rebuild every incompatible chat.
    ingest(&server, &fixture.identity, fixture.uploads(1, "recipe"))
        .await
        .unwrap();
    let after = server.state(&fixture.identity).await.unwrap();
    assert_eq!(after.silver_revision, before.silver_revision);
    assert_eq!(fixture.retained().await, retained);
    assert!(server.freshness(&fixture.identity).await.unwrap().nodes[0].views_current);
    assert_eq!(
        server
            .search(&fixture.identity, fixture.query())
            .await
            .unwrap()
            .semantic
            .len(),
        4
    );
    fixture.models.state.calls.lock().unwrap().clear();
    ingest(&server, &fixture.identity, fixture.uploads(1, "recipe"))
        .await
        .unwrap();
    assert!(fixture.models.state.calls.lock().unwrap().is_empty());
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_empty_title_recipe_bootstrap_and_duplicate_replay_stay_current() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let views = fixture.store.clone().with_build(titled());
    views.select_views(&fixture.identity, true).await.unwrap();
    let server = fixture.serve(views);
    let uploads = ingestion::source_uploads(1, "empty", Fixture::chat(), &[]);
    ingest(&server, &fixture.identity, uploads.clone())
        .await
        .unwrap();
    for _ in 0..2 {
        server
            .replay(&fixture.identity, fixture.models.path())
            .await
            .unwrap();
        ingest(&server, &fixture.identity, uploads.clone())
            .await
            .unwrap();
        let freshness = server.freshness(&fixture.identity).await.unwrap();
        assert!(freshness.nodes[0].views_current);
        assert_eq!(
            freshness.nodes[0].artifacts,
            Some(Artifacts {
                metadata: State::Ready,
                lexical: State::Ready,
                dense: State::Ready,
            })
        );
        let result = server
            .search(&fixture.identity, fixture.query())
            .await
            .unwrap();
        assert!(result.lexical.is_empty() && result.semantic.is_empty());
    }
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn qdrant_provider_and_role_indexes_are_required_on_existing_collections() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let open = || async {
        Store::open(
            &fixture.url,
            None,
            std::slice::from_ref(&fixture.identity.group_id),
            fixture.identity.dimensions,
            64 * 1024 * 1024,
            VectorIndex::default(),
            MemoryTier::Cached,
        )
        .await
    };
    open().await.unwrap();
    let path = format!(
        "{}/collections/{}",
        fixture.url,
        collection(&fixture.identity.group_id, false)
    );
    let indexed = || async {
        let info: serde_json::Value = reqwest::get(&path).await.unwrap().json().await.unwrap();
        ["provider", "role"].map(|field| {
            info["result"]["payload_schema"][field]["data_type"]
                .as_str()
                .map(str::to_owned)
        })
    };
    let keyword = || Some("keyword".to_owned());
    assert_eq!(indexed().await, [keyword(), keyword()]);
    // Interrupted setup must not be repaired by a reader.
    for field in ["provider", "role"] {
        reqwest::Client::new()
            .delete(format!("{path}/index/{field}?wait=true"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    }
    assert_eq!(indexed().await, [None, None]);
    assert!(open().await.is_err());
    assert_eq!(indexed().await, [None, None]);
    fixture
        .reopen(VectorIndex::default(), MemoryTier::Cached)
        .await
        .unwrap();
    assert_eq!(indexed().await, [keyword(), keyword()]);
    open().await.unwrap();
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn qdrant_read_open_does_not_create_missing_collections_or_vector_fields() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let absent = format!("{}-absent", fixture.identity.group_id);
    for (group, dimensions) in [(&absent, 4), (&fixture.identity.group_id, 8)] {
        assert!(
            Store::open(
                &fixture.url,
                None,
                std::slice::from_ref(group),
                dimensions,
                64 * 1024 * 1024,
                VectorIndex::default(),
                MemoryTier::Cached,
            )
            .await
            .is_err()
        );
    }
    for metadata in [false, true] {
        let response = reqwest::get(format!(
            "{}/collections/{}",
            fixture.url,
            collection(&absent, metadata)
        ))
        .await
        .unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::NOT_FOUND);
    }
    let info: serde_json::Value = reqwest::get(format!(
        "{}/collections/{}",
        fixture.url,
        collection(&fixture.identity.group_id, false)
    ))
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    let vectors = info["result"]["config"]["params"]["vectors"]
        .as_object()
        .unwrap();
    assert_eq!(vectors.len(), 1);
    assert_eq!(vectors["dense"]["size"], 4);
    fixture.cleanup().await;
}
