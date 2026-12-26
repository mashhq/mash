//! Native ingestion retries across a canonical commit and unfinished views.
use super::*;

#[tokio::test]
async fn qdrant_retry_rejects_changed_or_missing_canonical_messages() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "original"),
    )
    .await
    .unwrap();
    let retained = fixture.retained().await;
    fixture
        .store
        .put_node_views(
            &fixture.identity,
            &NodeViews::empty(&fixture.store, &fixture.identity),
        )
        .await
        .unwrap();
    for messages in [
        fixture.messages("changed"),
        vec![fixture.messages("original").remove(0)],
    ] {
        let conflicting = Upload::new(
            "installation".into(),
            3,
            Command::AppendMessages {
                attempt: "scan-1-thread".into(),
                offset: 0,
                messages: messages
                    .into_iter()
                    .map(|message| mash_ingest::NormalizedMessage {
                        source: None,
                        id: message.id,
                        ordinal: message.ordinal,
                        context: message.context,
                        role: message.role,
                        content: message.content,
                        dialogue_text: Some(message.projection),
                        created_at: message.created_at,
                        attachments: Vec::new(),
                        tools: message.tools,
                        origin: mash_model::message_origin::MessageOrigin::Person,
                    })
                    .collect(),
            },
        )
        .unwrap();
        assert!(
            fixture
                .server
                .ingest(&fixture.identity, &conflicting)
                .await
                .is_err()
        );
        assert_eq!(fixture.retained().await, retained);
        assert!(
            !fixture
                .server
                .freshness(&fixture.identity)
                .await
                .unwrap()
                .nodes[0]
                .views_current
        );
    }
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "original"),
    )
    .await
    .unwrap();
    assert_eq!(fixture.search().await.semantic.len(), 2);
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_retry_removes_documents_deleted_by_an_interrupted_forget() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "removed"),
    )
    .await
    .unwrap();
    let mut chat = Fixture::chat();
    chat.id = "untracked".into();
    let mut partial = Documents::new(&fixture.identity);
    for mut message in fixture.messages("partial") {
        message.id = format!("untracked-{}", message.id);
        message.chat_id.clone_from(&chat.id);
        partial
            .push(&fixture.store, &fixture.identity, &chat, message)
            .await
            .unwrap();
    }
    partial.finish(&fixture.store).await.unwrap();
    let interrupted = fixture
        .serve(fixture.store.clone())
        .with_views_interruption();
    assert!(
        interrupted
            .forget(&fixture.identity, ingestion::forget())
            .await
            .is_err()
    );
    assert_eq!(
        fixture
            .history
            .counts(&fixture.identity)
            .await
            .unwrap()
            .messages,
        0
    );
    fixture
        .server
        .forget(&fixture.identity, ingestion::forget())
        .await
        .unwrap();
    assert!(
        fixture
            .server
            .freshness(&fixture.identity)
            .await
            .unwrap()
            .nodes[0]
            .views_current
    );
    let results = fixture.search().await;
    assert!(results.semantic.is_empty());
    assert!(results.lexical.is_empty());
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_concurrent_retries_keep_views_with_latest_canonical_history() {
    for retry_first in [false, true] {
        let fixture = Fixture::new(VectorIndex::default()).await;
        ingest(
            &fixture.server,
            &fixture.identity,
            fixture.uploads(1, "initial"),
        )
        .await
        .unwrap();
        let initial = fixture.uploads(1, "initial");
        let replacement = fixture.uploads(2, "newest");
        let retry = ingest(&fixture.server, &fixture.identity, initial);
        let write = ingest(&fixture.server, &fixture.identity, replacement);
        let (retried, written) = if retry_first {
            tokio::join!(retry, write)
        } else {
            let (written, retried) = tokio::join!(write, retry);
            (retried, written)
        };
        retried.unwrap();
        written.unwrap();
        assert_eq!(
            fixture
                .server
                .state(&fixture.identity)
                .await
                .unwrap()
                .revision,
            2
        );
        assert!(
            fixture
                .server
                .freshness(&fixture.identity)
                .await
                .unwrap()
                .nodes[0]
                .views_current
        );
        let results = fixture.search().await;
        assert_eq!(results.semantic.len(), 2);
        assert!(
            results
                .documents
                .iter()
                .all(|doc| doc.projection.contains("newest"))
        );
        fixture.cleanup().await;
    }
}

#[tokio::test]
async fn qdrant_native_cleanup_preserves_other_nodes() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let other = Scope {
        node_id: "other".into(),
        ..fixture.identity.clone()
    };
    let chat = Fixture::chat();
    for operation in 0..3 {
        for identity in [&fixture.identity, &other] {
            let mut documents = Documents::new(identity);
            let mut message = fixture.messages("native").remove(0);
            message.chat_id.clone_from(&chat.id);
            documents
                .push(&fixture.store, identity, &chat, message)
                .await
                .unwrap();
            documents.finish(&fixture.store).await.unwrap();
        }
        match operation {
            0 => fixture
                .store
                .retain_node_chats(&fixture.identity, Vec::new())
                .await
                .unwrap(),
            1 => fixture
                .store
                .retain_documents(&fixture.identity, [(chat.id.clone(), Vec::new())])
                .await
                .unwrap(),
            _ => fixture
                .store
                .delete_node_documents(&fixture.identity)
                .await
                .unwrap(),
        }
        let name = collection(&fixture.identity.group_id, false);
        let native = fixture
            .store
            .api
            .retrieve::<Document>(
                &name,
                &[
                    document_id(&fixture.identity.node_id, "message-0"),
                    document_id(&other.node_id, "message-0"),
                ],
            )
            .await
            .unwrap();
        assert_eq!(native.len(), 1);
        assert_eq!(native[0].payload.node_id, other.node_id);
    }
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_retains_current_anchors_in_a_window_of_chats() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let mut documents = Documents::new(&fixture.identity);
    let mut message_ids = Vec::new();
    for chat_id in ["edited", "emptied", "unrelated"] {
        let mut chat = Fixture::chat();
        chat.id = chat_id.to_owned();
        for mut message in fixture.messages("native") {
            message.chat_id.clone_from(&chat.id);
            message.id = format!("{chat_id}-{}", message.id);
            message_ids.push(document_id(&fixture.identity.node_id, &message.id));
            documents
                .push(&fixture.store, &fixture.identity, &chat, message)
                .await
                .unwrap();
        }
    }
    documents.finish(&fixture.store).await.unwrap();
    fixture
        .store
        .retain_documents(
            &fixture.identity,
            [
                ("edited".to_owned(), vec!["edited-message-0".to_owned()]),
                ("emptied".to_owned(), Vec::new()),
            ],
        )
        .await
        .unwrap();
    let name = collection(&fixture.identity.group_id, false);
    let mut retained: Vec<_> = fixture
        .store
        .api
        .retrieve::<Document>(&name, &message_ids)
        .await
        .unwrap()
        .into_iter()
        .map(|point| point.payload.unit.anchor)
        .collect();
    retained.sort_unstable();
    assert_eq!(
        retained,
        [
            "edited-message-0",
            "unrelated-message-0",
            "unrelated-message-1"
        ]
    );
    fixture.cleanup().await;
}
