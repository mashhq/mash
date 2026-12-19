use super::{HistoryStore, tests::*};
use crate::{
    shared::{protocol, server::Identity},
    store::Store,
    views::{
        config::{Build, Representations},
        qdrant,
    },
};
use mash_ingest::ingestion::Command;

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

async fn fixture() -> (HistoryStore, Identity, qdrant::Store, Store) {
    let history = HistoryStore::for_test().await.unwrap();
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
    );
    (history, identity, views, store)
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant"]
#[expect(
    clippy::too_many_lines,
    reason = "one durable sequence spans canonical commit, index interruption, replay and forget"
)]
async fn postgres_ingestion_search_interruption_repair_and_forget_privacy() {
    let (history, identity, views, store) = fixture().await;
    let store = store.with_views_partial_interruption();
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
    let accepted = store.ingest(&identity, &commit).await.unwrap();
    assert_eq!(accepted.history_revision, 1);
    // Replay still attempts to repair the projection while the scan is open.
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
    assert_eq!(receipt, accepted);
    assert_eq!(store.ingest(&identity, &commit).await.unwrap(), receipt);
    assert!(!store.views_current(&identity).await.unwrap());
    store
        .ingest(
            &identity,
            &upload(
                5,
                Command::FinishScan {
                    scan: "scan".into(),
                    complete: true,
                },
            ),
        )
        .await
        .unwrap();
    assert!(store.views_current(&identity).await.unwrap());
    let candidates = store.search(&identity, query()).await.unwrap();
    assert_eq!(candidates.lexical.len(), 1);
    assert_eq!(candidates.lexical[0].content, "persistent search evidence");
    // A new scan changes source assurance before any canonical rows change.
    // A previously certified search revision must stop claiming readiness.
    store
        .ingest(
            &identity,
            &upload(
                6,
                Command::StartScan {
                    scan: "next".into(),
                    provider: crate::provider::Provider::Codex,
                    interpretation_version: mash_ingest::certificate::interpretation_version(
                        crate::provider::Provider::Codex,
                    ),
                    authoritative: false,
                    cutoff_modified_ns: None,
                    selection: mash_ingest::ingestion::Selection::Everything,
                },
            ),
        )
        .await
        .unwrap();
    assert!(!store.views_current(&identity).await.unwrap());
    let node = store.freshness(&identity).await.unwrap().nodes.remove(0);
    assert!(!node.lexical_current);
    assert!(!node.views_current);
    assert_eq!(history.counts(&identity).await.unwrap().messages, 1);
    store
        .ingest(
            &identity,
            &upload(
                7,
                Command::FinishScan {
                    scan: "next".into(),
                    complete: true,
                },
            ),
        )
        .await
        .unwrap();
    assert!(store.views_current(&identity).await.unwrap());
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

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant"]
#[expect(
    clippy::too_many_lines,
    reason = "one retained-history lifecycle verifies empty certification and unknown-source invalidation"
)]
async fn postgres_empty_scan_and_retained_source_versions_control_view_readiness() {
    let (history, identity, views, store) = fixture().await;
    assert!(store.freshness(&identity).await.unwrap().nodes.is_empty());
    store
        .ingest(&identity, &upload(1, start("empty")))
        .await
        .unwrap();
    assert!(!store.views_current(&identity).await.unwrap());
    let receipt = store
        .ingest(
            &identity,
            &upload(
                2,
                Command::FinishScan {
                    scan: "empty".into(),
                    complete: true,
                },
            ),
        )
        .await
        .unwrap();
    assert_eq!(receipt.history_revision, 0);
    assert!(store.views_current(&identity).await.unwrap());
    assert!(store.freshness(&identity).await.unwrap().nodes[0].lexical_current);
    assert_eq!(history.counts(&identity).await.unwrap().messages, 0);

    for (index, command) in [
        start("source"),
        begin("source", "attempt"),
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![message("retained")],
        },
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: 1,
        },
        Command::FinishScan {
            scan: "source".into(),
            complete: true,
        },
    ]
    .into_iter()
    .enumerate()
    {
        store
            .ingest(&identity, &upload(index as u64 + 3, command))
            .await
            .unwrap();
    }
    assert!(store.views_current(&identity).await.unwrap());
    // Every source was read by this build: nothing to read again.
    assert_eq!(
        store.freshness(&identity).await.unwrap().nodes[0].reread,
        None
    );
    // Operator imports can retain a source whose interpreter is unknown.
    // Replaying the search index must never certify that source as current.
    sqlx::query("UPDATE mash.source_contributions SET interpretation_version=0 WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&history.pool)
        .await
        .unwrap();
    store
        .ingest(&identity, &upload(8, start("recheck")))
        .await
        .unwrap();
    store
        .ingest(
            &identity,
            &upload(
                9,
                Command::FinishScan {
                    scan: "recheck".into(),
                    complete: false,
                },
            ),
        )
        .await
        .unwrap();
    assert!(!store.views_current(&identity).await.unwrap());
    let freshness = store.freshness(&identity).await.unwrap();
    assert_eq!(
        freshness.nodes[0]
            .source_coverage
            .as_ref()
            .unwrap()
            .completeness,
        mash_ingest::certificate::Completeness::Unverified
    );
    assert!(!freshness.nodes[0].lexical_current);
    assert!(!freshness.nodes[0].views_current);
    // Status and doctor name the sources an earlier reading left.
    assert_eq!(
        freshness.nodes[0].reread,
        Some(crate::shared::Reread {
            sources: 1,
            total: 1,
            agents: [(crate::provider::Provider::Codex, 1)].into(),
        })
    );
    assert!(
        views
            .node_views(&identity)
            .await
            .unwrap()
            .unwrap()
            .history
            .is_none()
    );
    assert_eq!(history.counts(&identity).await.unwrap().messages, 1);
    for metadata in [false, true] {
        views
            .api
            .delete_collection(&qdrant::collection(&identity.group_id, metadata))
            .await
            .unwrap();
    }
    history.retire(&identity).await.unwrap();
}
