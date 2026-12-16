//! What an annotation run reads of a chat whose chapters come from the
//! vectors stored in Qdrant: the same chapters `found_chapters` serves, each
//! read by its own ordinals and masked, before and after the service is
//! opened again, and nothing once the chat is forgotten.
use super::chapters::{conversation, record, store_vector};
use super::*;
use crate::shared::protocol::annotations::{ChatRef, Speaker};
use crate::shared::protocol::chapters::ChapterBasis;

#[tokio::test(flavor = "multi_thread")]
async fn qdrant_annotation_reads_chapters_from_stored_vectors_by_their_ordinals() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let request = |turn: usize| {
        if turn == 8 {
            "now use password=hunter2abc to open the staging release workflow".to_owned()
        } else {
            format!("please look at part {turn} of the current subject")
        }
    };
    let messages = conversation("noted", 16, request, |_| 0);
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(1, "scan-1", record("noted"), &messages),
    )
    .await
    .unwrap();
    for message in &messages {
        let turn = usize::try_from(message.ordinal).unwrap() / 2;
        let vector = if turn < 8 {
            [1.0, 0.1, 0.0, 0.0]
        } else {
            [0.0, 0.1, 1.0, 0.0]
        };
        store_vector(&fixture, &message.id, vector).await;
    }
    let chat = ChatRef {
        node_id: fixture.identity.node_id.clone(),
        chat_id: "noted".into(),
    };
    let check = |server: &Server| {
        let server = server.clone();
        let chat = chat.clone();
        let identity = fixture.identity.clone();
        async move {
            let found = server
                .annotation_chapters(&identity, &chat)
                .await
                .unwrap()
                .unwrap();
            assert!(!found.whole);
            let starts: Vec<i64> = found
                .chapters
                .iter()
                .map(|chapter| chapter.first_ordinal)
                .collect();
            assert_eq!(starts, [0, 16]);
            let second = server
                .chapter_input(&found, "noted", &found.chapters[1])
                .await
                .unwrap()
                .unwrap();
            // Only the chapter's own lines, masked.
            assert_eq!(second.dialogue.len(), 16);
            assert!(second.dialogue.iter().all(|line| line.ordinal >= 16));
            assert_eq!(second.dialogue[0].by, Speaker::Person);
            assert!(second.dialogue[0].text.contains("[REDACTED_SECRET]"));
            assert_ne!(second.section.lines.len(), 0);
        }
    };
    let chapters = server_chapters(&fixture).await;
    assert_eq!(chapters, ChapterBasis::Similarity);
    check(&fixture.server).await;
    // Opened again, as after a restart: the same chapters from the index.
    let reopened = fixture
        .reopen(VectorIndex::default(), MemoryTier::Cached)
        .await
        .unwrap();
    check(&reopened).await;
    // Forgotten, the chat has nothing to read.
    fixture
        .server
        .forget(
            &fixture.identity,
            protocol::Forget {
                id: "noted".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    assert!(
        fixture
            .server
            .annotation_chapters(&fixture.identity, &chat)
            .await
            .unwrap()
            .is_none()
    );
    fixture.cleanup().await;
}

async fn server_chapters(fixture: &Fixture) -> ChapterBasis {
    super::chapters::chapters(&fixture.server, &fixture.identity, "noted")
        .await
        .basis
}
