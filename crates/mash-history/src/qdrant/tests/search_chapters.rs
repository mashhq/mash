//! A search hit carries its chapter only from chapters the service already
//! holds for the chat as it is now, never by finding them.
use super::chapters::{MINUTE, chapters, conversation, record};
use super::*;
use crate::search_results::MatchChapter;

/// The word-search hits for "zebrafish", by message ID, with their chapters.
async fn found(fixture: &Fixture) -> Vec<(String, Option<MatchChapter>)> {
    let mut query = fixture.query();
    query.intent = crate::views::exact::Intent::ExactMention;
    query.query = "zebrafish".into();
    let mut hits = fixture
        .server
        .search(&fixture.identity, query)
        .await
        .unwrap()
        .lexical
        .into_iter()
        .map(|hit| (hit.id, hit.chapter))
        .collect::<Vec<_>>();
    hits.sort_by(|a, b| a.0.cmp(&b.0));
    hits
}

#[tokio::test(flavor = "multi_thread")]
async fn qdrant_search_hits_carry_chapters_only_from_the_cache() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let away = |turn: usize| if turn == 7 { 5 * 60 * MINUTE } else { 0 };
    let request = |turn: usize| {
        if turn == 2 || turn == 10 {
            format!("please look at the zebrafish in part {turn}")
        } else {
            format!("please look at part {turn} of the current subject")
        }
    };
    let mut messages = conversation("paused", 14, request, away);
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(1, "scan-1", record("paused"), &messages),
    )
    .await
    .unwrap();

    // Nothing has read the chat's chapters, and search does not find them.
    let ids = ["paused-20".to_owned(), "paused-4".to_owned()];
    let missed = found(&fixture).await;
    assert_eq!(
        missed,
        ids.iter().map(|id| (id.clone(), None)).collect::<Vec<_>>()
    );

    // Once the chat page has read them, each hit is placed by position.
    let read = chapters(&fixture.server, &fixture.identity, "paused").await;
    assert_eq!(read.chapters.len(), 2);
    let place = |number: u64| {
        let chapter = &read.chapters[usize::try_from(number).unwrap() - 1];
        Some(MatchChapter {
            number,
            count: 2,
            message_id: chapter.message_id.clone(),
            started_at: chapter.started_at,
        })
    };
    assert_eq!(
        found(&fixture).await,
        [(ids[0].clone(), place(2)), (ids[1].clone(), place(1)),]
    );

    // The chat grows: the held chapters describe an earlier revision, so the
    // hits carry none until the chapters are read again.
    messages.extend(conversation("paused", 16, request, away).split_off(28));
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(6, "scan-2", record("paused"), &messages),
    )
    .await
    .unwrap();
    assert_eq!(found(&fixture).await, missed);
    chapters(&fixture.server, &fixture.identity, "paused").await;
    let placed = found(&fixture).await;
    assert_eq!(placed[1], (ids[1].clone(), place(1)));
    let second = placed[0].1.as_ref().unwrap();
    assert_eq!(second.number, 2);
    fixture.cleanup().await;
}
