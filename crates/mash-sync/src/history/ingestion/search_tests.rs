use super::{HistoryStore, tests::*};
use crate::{
    shared::{
        protocol,
        server::{Identity, store::Store},
    },
    views::{
        config::{Build, Representations},
        qdrant,
    },
};
use mash_silver::ingestion::Command;

fn query() -> protocol::Search {
    protocol::Search {
        match_mode: crate::views::matching::Mode::Strict,
        vector_policy: None,
        intent: crate::views::exact::Intent::ExactMention,
        unit: crate::search_results::SearchUnit::Messages,
        query: "persistent".into(),
        generation: crate::semantic::SHARED_EMBEDDING_GENERATION.into(),
        vector: Vec::new(),
        provider: None,
        days: None,
        exclude_self: false,
        filter: None,
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant"]
#[expect(
    clippy::too_many_lines,
    reason = "one durable sequence spans canonical commit, index interruption, replay and forget"
)]
async fn postgres_ingestion_search_interruption_repair_and_forget_privacy() {
    let history = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "search-recovery".into(),
        generation: crate::semantic::SHARED_EMBEDDING_GENERATION.into(),
        dimensions: 384,
    };
    history.admit(&identity).await.unwrap();
    let endpoints = mash_model::test_support::qdrant::endpoints();
    let views = qdrant::Store::connect(
        (&endpoints.url, endpoints.grpc_url()),
        None,
        std::slice::from_ref(&identity.group_id),
        384,
        64 * 1024 * 1024,
        qdrant::VectorIndex::default(),
        qdrant::MemoryPolicy::default(),
    )
    .await
    .unwrap()
    .with_build(Build {
        representations: Representations::LexicalOnly,
        ..Build::default()
    });
    views.select_views(&identity, false).await.unwrap();
    views.select_query(&identity, false).await.unwrap();
    let store = Store::new(
        history.clone(),
        views.clone(),
        64 * 1024 * 1024,
        std::slice::from_ref(&identity),
    )
    .with_views_partial_interruption();
    for (index, command) in [
        start("scan"),
        begin("scan", "attempt"),
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![message("persistent search evidence")],
        },
    ]
    .into_iter()
    .enumerate()
    {
        store
            .ingest(&identity, &upload(index as u64 + 1, command))
            .await
            .unwrap();
    }
    let commit = upload(
        4,
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: 1,
        },
    );
    assert!(
        store
            .ingest(&identity, &commit)
            .await
            .unwrap_err()
            .error
            .message
            .contains("after document writes")
    );
    assert_eq!(history.counts(&identity).await.unwrap().messages, 1);
    assert!(!store.views_current(&identity).await.unwrap());
    // Search must reject the partially updated index until its projection
    // evidence agrees with canonical history.
    assert!(
        store
            .search(&identity, query())
            .await
            .unwrap()
            .lexical
            .is_empty()
    );
    store.clear_views_partial_interruption();
    let receipt = store.ingest(&identity, &commit).await.unwrap();
    assert_eq!(receipt.history_revision, 1);
    assert_eq!(store.ingest(&identity, &commit).await.unwrap(), receipt);
    assert!(store.views_current(&identity).await.unwrap());
    let candidates = store.search(&identity, query()).await.unwrap();
    assert_eq!(candidates.lexical.len(), 1);
    assert_eq!(candidates.lexical[0].content, "persistent search evidence");
    // Missing dense vectors must leave current word-search documents usable.
    let mut pending = views.node_views(&identity).await.unwrap().unwrap();
    let mut projection = pending.projections.get("chat").unwrap().clone();
    projection.complete = false;
    pending.projections.insert("chat".into(), projection);
    views.put_node_views(&identity, &pending).await.unwrap();
    assert_eq!(
        store
            .search(&identity, query())
            .await
            .unwrap()
            .lexical
            .len(),
        1
    );

    // Simulate process loss immediately after the canonical forget commits.
    // Its old Qdrant points remain present until the next repair.
    let forgotten = history.forget(&identity, "chat").await.unwrap();
    assert_eq!(forgotten.revision, 2);
    let nodes = std::collections::BTreeSet::from([identity.node_id.clone()]);
    assert_eq!(
        views
            .search(&identity, query(), &nodes)
            .await
            .unwrap()
            .lexical
            .len(),
        1
    );
    let candidates = store.search(&identity, query()).await.unwrap();
    assert!(candidates.lexical.is_empty());
    assert!(candidates.semantic.is_empty());
    assert!(candidates.documents.is_empty());
    let typing = store.search_typing(&identity, query()).await.unwrap();
    assert!(typing.lexical.is_empty());
    assert!(typing.documents.is_empty());
    let repaired = store
        .forget(
            &identity,
            protocol::Forget {
                id: "chat".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(repaired.revision, forgotten.revision);
    assert_eq!(repaired.id, forgotten.id);
    assert!(repaired.forgotten);
    assert!(store.views_current(&identity).await.unwrap());
    assert!(
        views
            .search(&identity, query(), &nodes)
            .await
            .unwrap()
            .lexical
            .is_empty()
    );
    for metadata in [false, true] {
        views
            .api
            .delete_collection(&qdrant::collection(&identity.group_id, metadata))
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&history.pool)
        .await
        .unwrap();
}
