//! Chapters read stored vectors and history, never embed, and never go
//! stale; the names Mashy wrote are kept for their boundaries.
use super::*;
use crate::shared::protocol::chapters::{
    ChapterBasis, ChapterBoundary, ChapterName, ChapterNames, Chapters, ChatChapters,
};

pub(super) const MINUTE: i64 = 60 * 1000;

/// A chat of `turns` person turns, each answered once. The person asks
/// `request(turn)`; `away` is how long they were gone before a turn.
pub(super) fn conversation(
    chat: &str,
    turns: usize,
    request: impl Fn(usize) -> String,
    away: impl Fn(usize) -> i64,
) -> Vec<MessageRecord> {
    let mut clock = 1_000_000;
    let mut messages = Vec::new();
    for turn in 0..turns {
        clock += away(turn);
        for (role, text) in [
            (crate::role::Role::User, request(turn)),
            (
                crate::role::Role::Assistant,
                format!("done with step {turn}"),
            ),
        ] {
            clock += MINUTE;
            let ordinal = i64::try_from(messages.len()).unwrap();
            messages.push(MessageRecord {
                source: None,
                attachments: Vec::new(),
                id: format!("{chat}-{ordinal}"),
                chat_id: chat.into(),
                ordinal,
                context: crate::message_context::MessageContext::Linear,
                role,
                content: text.clone(),
                projection: text,
                created_at: Some(clock),
                generation: None,
                vector: None,
                tools: crate::tools::Activity::default(),
                origin: mash_model::message_origin::MessageOrigin::Person,
            });
        }
    }
    messages
}

pub(super) fn record(chat: &str) -> ChatRecord {
    ChatRecord {
        id: chat.into(),
        ..Fixture::chat()
    }
}

/// Replace the vector the index stores for one message, as a different
/// model would have written it.
pub(super) async fn store_vector(fixture: &Fixture, message: &str, vector: [f64; 4]) {
    reqwest::Client::new()
        .post(format!(
            "{}/collections/{}/points/payload?wait=true",
            fixture.url,
            collection(&fixture.identity.group_id, false)
        ))
        .json(&serde_json::json!({
            "payload": {"vector": vector},
            "points": [document_id(&fixture.identity.node_id, message)],
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
}

pub(super) async fn chapters(server: &Server, identity: &Scope, chat: &str) -> ChatChapters {
    server
        .chapters(
            identity,
            Chapters {
                node_id: identity.node_id.clone(),
                chat_id: chat.into(),
            },
        )
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn qdrant_chapters_come_from_stored_vectors_and_follow_the_chat() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let request = |turn: usize| {
        if turn == 8 {
            "now use password=hunter2abc to open the staging release workflow".to_owned()
        } else {
            format!("please look at part {turn} of the current subject")
        }
    };
    let mut messages = conversation("shift", 16, request, |_| 0);
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(1, "scan-1", record("shift"), &messages),
    )
    .await
    .unwrap();
    // The fixture model embeds every message alike; the stored vectors are
    // replaced with two subjects, which only a reader of them can see.
    for message in &messages {
        let turn = usize::try_from(message.ordinal).unwrap() / 2;
        let vector = if turn < 8 {
            [1.0, 0.1, 0.0, 0.0]
        } else {
            [0.0, 0.1, 1.0, 0.0]
        };
        store_vector(&fixture, &message.id, vector).await;
    }
    let found = chapters(&fixture.server, &fixture.identity, "shift").await;
    assert_eq!(found.basis, ChapterBasis::Similarity);
    assert_eq!(found.notice, None);
    let starts = found
        .chapters
        .iter()
        .map(|chapter| (chapter.first_ordinal, chapter.boundary))
        .collect::<Vec<_>>();
    assert_eq!(
        starts,
        [(0, ChapterBoundary::Start), (16, ChapterBoundary::Shift)]
    );
    let opening = found.chapters[1].opening.as_deref().unwrap();
    assert!(
        opening.contains("[REDACTED_SECRET]") && !opening.contains("hunter2"),
        "{opening}"
    );
    assert_eq!(found.chapters[1].title, None);
    assert_eq!(found.chapters[1].message_id, "shift-16");

    // A new message changes the chat's revision, so the chapters follow it.
    messages.extend(conversation("shift", 17, request, |_| 0).split_off(32));
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(6, "scan-2", record("shift"), &messages),
    )
    .await
    .unwrap();
    let grown = chapters(&fixture.server, &fixture.identity, "shift").await;
    assert_eq!(grown.chapters.last().unwrap().last_ordinal, 33);

    // Forgetting the chat removes its chapters with it.
    fixture
        .server
        .forget(
            &fixture.identity,
            protocol::Forget {
                id: "shift".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    let error = fixture
        .server
        .chapters(
            &fixture.identity,
            Chapters {
                node_id: fixture.identity.node_id.clone(),
                chat_id: "shift".into(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::NotFound);
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn qdrant_chapters_fall_back_to_pauses_without_current_vectors() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let away = |turn: usize| if turn == 7 { 5 * 60 * MINUTE } else { 0 };
    let messages = conversation(
        "paused",
        14,
        |turn| format!("please look at part {turn} of the current subject"),
        away,
    );
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(1, "scan-1", record("paused"), &messages),
    )
    .await
    .unwrap();
    // A service configured for another model has no current vectors here.
    let other = Scope {
        generation: "fixture:other:4".into(),
        ..fixture.identity.clone()
    };
    let found = chapters(&fixture.server, &other, "paused").await;
    assert_eq!(found.basis, ChapterBasis::Pauses);
    assert!(found.notice.as_deref().unwrap().contains("long pauses"));
    let starts = found
        .chapters
        .iter()
        .map(|chapter| (chapter.first_ordinal, chapter.boundary, chapter.turns))
        .collect::<Vec<_>>();
    assert_eq!(
        starts,
        [
            (0, ChapterBoundary::Start, Some(7)),
            (14, ChapterBoundary::Pause, Some(7))
        ]
    );
    // The current model's vectors are alike, so only the pause divides it.
    let current = chapters(&fixture.server, &fixture.identity, "paused").await;
    assert_eq!(current.basis, ChapterBasis::Similarity);
    assert_eq!(current.chapters.len(), 2);
    fixture.cleanup().await;
}

pub(super) fn named(
    chapter: &crate::shared::protocol::chapters::Chapter,
    title: &str,
) -> ChapterName {
    ChapterName {
        message_id: chapter.message_id.clone(),
        last_ordinal: chapter.last_ordinal,
        messages: chapter.messages,
        title: title.into(),
        description: format!("What happened while {title}."),
    }
}

async fn keep(
    fixture: &Fixture,
    summary: &str,
    names: Vec<ChapterName>,
) -> Result<ChatChapters, crate::AppError> {
    fixture
        .server
        .keep_chapter_names(
            &fixture.identity,
            ChapterNames {
                node_id: fixture.identity.node_id.clone(),
                chat_id: "paused".into(),
                summary: summary.into(),
                chapters: names,
            },
        )
        .await
}

/// Names for boundaries the chat no longer has, and text that is not
/// plain, are refused, and nothing is kept.
async fn refusals_keep_nothing(fixture: &Fixture, found: &ChatChapters, summary: &str) {
    let mut stale = named(&found.chapters[1], "Second part");
    stale.last_ordinal -= 1;
    let refused = keep(
        fixture,
        summary,
        vec![named(&found.chapters[0], "First part"), stale],
    )
    .await
    .unwrap_err();
    assert_eq!(refused.error.kind, crate::ErrorKind::Conflict);
    let refused = keep(
        fixture,
        summary,
        vec![
            named(&found.chapters[0], "**First**"),
            named(&found.chapters[1], "Second part"),
        ],
    )
    .await
    .unwrap_err();
    assert!(
        refused.error.message.contains("chapters[1].title"),
        "{refused:?}"
    );
    let untouched = fixture
        .history
        .chapter_names(&fixture.identity, "paused")
        .await
        .unwrap();
    assert!(untouched.summary.is_none() && untouched.names.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn qdrant_chapter_names_are_kept_for_their_boundaries_and_forgotten_with_the_chat() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let away = |turn: usize| if turn == 7 { 5 * 60 * MINUTE } else { 0 };
    let request = |turn: usize| format!("please look at part {turn} of the current subject");
    let mut messages = conversation("paused", 14, request, away);
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(1, "scan-1", record("paused"), &messages),
    )
    .await
    .unwrap();
    let found = chapters(&fixture.server, &fixture.identity, "paused").await;
    assert_eq!(found.chapters.len(), 2);
    let summary = "Worked through the first subject, came back after a break with key AKIAIOSFODNN7EXAMPLE and finished it.";

    refusals_keep_nothing(&fixture, &found, summary).await;

    let kept = keep(
        &fixture,
        summary,
        vec![
            named(&found.chapters[0], "First part"),
            named(&found.chapters[1], "Second part"),
        ],
    )
    .await
    .unwrap();
    let summary = kept.summary.as_deref().unwrap();
    assert!(
        summary.contains("[REDACTED") && !summary.contains("AKIA"),
        "{summary}"
    );
    assert_eq!(kept.chapters[1].title.as_deref(), Some("Second part"));
    let read = chapters(&fixture.server, &fixture.identity, "paused").await;
    assert_eq!(read, kept);

    // Indexing the same chat again replaces its row and keeps the names.
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(6, "scan-2", record("paused"), &messages),
    )
    .await
    .unwrap();
    assert_eq!(
        chapters(&fixture.server, &fixture.identity, "paused").await,
        kept
    );

    // The chat grows: the last chapter's name and the summary no longer
    // fit it, while the first chapter keeps its name.
    messages.extend(conversation("paused", 16, request, away).split_off(28));
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(11, "scan-3", record("paused"), &messages),
    )
    .await
    .unwrap();
    let grown = chapters(&fixture.server, &fixture.identity, "paused").await;
    assert_eq!(grown.chapters.len(), 2);
    assert_eq!(grown.chapters[0].title.as_deref(), Some("First part"));
    assert_eq!(grown.chapters[1].title, None);
    assert_eq!(grown.summary, None);

    // Forgetting the chat deletes what was kept for it.
    fixture
        .server
        .forget(
            &fixture.identity,
            protocol::Forget {
                id: "paused".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    let gone = fixture
        .history
        .chapter_names(&fixture.identity, "paused")
        .await
        .unwrap();
    assert!(gone.summary.is_none() && gone.names.is_empty(), "{gone:?}");
    fixture.cleanup().await;
}
