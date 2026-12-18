use super::*;
use crate::views::readiness::State;

#[tokio::test]
async fn service_assistant_pages_scoped_word_search_without_local_models() {
    use crate::search_filter::{Filter, Scope as SearchScope, Subagents};
    use crate::search_results::{Results, SearchUnit};
    use crate::store::AssistantSearchOptions;
    use crate::views::{exact::Intent, matching::Mode};

    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "idempotency"),
    )
    .await
    .unwrap();
    let server = Server::new(
        fixture.history.clone(),
        fixture.store.clone(),
        64 * 1024 * 1024,
        std::slice::from_ref(&fixture.identity),
    );
    let mut scope = SearchScope {
        match_mode: Mode::Flexible,
        filter: Filter::Chat(vec!["thread".into()]),
        node: fixture.identity.node_id.clone(),
        subagents: Subagents::Excluded,
    };
    let page = |offset, intent| AssistantSearchOptions {
        unit: SearchUnit::Messages,
        intent,
        limit: 1,
        offset,
    };
    let first = server
        .assistant_search(
            &fixture.identity,
            "idempotency",
            &scope,
            page(0, Intent::RelatedDiscussion),
        )
        .await
        .unwrap();
    assert!(first.lexical_reason.is_some());
    assert_eq!(first.next_offset, Some(1));
    let second = server
        .assistant_search(
            &fixture.identity,
            "idempotency",
            &scope,
            page(1, Intent::ExactMention),
        )
        .await
        .unwrap();
    assert_eq!(second.lexical_reason, None);
    assert_eq!(second.next_offset, None);
    let (Results::Messages(first), Results::Messages(second)) = (first.results, second.results)
    else {
        panic!("assistant search must respect the requested message grain");
    };
    assert_ne!(first[0].id, second[0].id);
    assert!(
        first
            .iter()
            .chain(&second)
            .all(|hit| hit.chat_id == "thread")
    );

    scope.filter = Filter::Chat(vec!["absent".into()]);
    let excluded = server
        .assistant_search(
            &fixture.identity,
            "idempotency",
            &scope,
            page(0, Intent::ExactMention),
        )
        .await
        .unwrap();
    assert!(matches!(excluded.results, Results::Messages(hits) if hits.is_empty()));
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_flexible_lexical_search_matches_prefixes_and_typos() {
    use crate::views::matching::{Kind, Mode};
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "idempotency redis4"),
    )
    .await
    .unwrap();
    for (text, kind) in [("idemp", Kind::Prefix), ("idempotnecy", Kind::Typo)] {
        let mut input = exact_query(&fixture, text);
        input.match_mode = Mode::Flexible;
        let result = fixture
            .server
            .search(&fixture.identity, input)
            .await
            .unwrap();
        assert_eq!(result.lexical.len(), 2, "{text}");
        assert!(
            result
                .lexical
                .iter()
                .all(|h| h.lexical_match.as_ref().is_some_and(|e| e.kind == kind))
        );
        let mut input = fixture.query();
        input.query = text.into();
        input.match_mode = Mode::Flexible;
        let result = fixture
            .server
            .search(&fixture.identity, input)
            .await
            .unwrap();
        assert_eq!(result.lexical.len(), 2, "hybrid lexical {text}");
        assert!(
            result
                .lexical
                .iter()
                .all(|h| h.lexical_match.as_ref().is_some_and(|e| e.kind == kind))
        );
        assert_eq!(lexical(&fixture, &fixture.server, text).await, 0);
    }
    for text in ["redis40", "\"idemp\""] {
        let mut input = exact_query(&fixture, text);
        input.match_mode = Mode::Flexible;
        assert!(
            fixture
                .server
                .search(&fixture.identity, input)
                .await
                .unwrap()
                .lexical
                .is_empty()
        );
    }
    let mut input = exact_query(&fixture, "idemp");
    input.match_mode = Mode::Flexible;
    input.filter = Some(crate::search_filter::Filter::Chat(vec!["absent".into()]));
    assert!(
        fixture
            .server
            .search(&fixture.identity, input)
            .await
            .unwrap()
            .lexical
            .is_empty()
    );
    let mut messages = fixture.messages("idempotency");
    messages[0].content = "idemp".into();
    messages[0].projection = "idemp".into();
    let uploads = ingestion::source_uploads(6, "scan-2", Fixture::chat(), &messages);
    ingest(&fixture.server, &fixture.identity, uploads)
        .await
        .unwrap();
    let mut input = fixture.query();
    input.query = "idemp".into();
    input.match_mode = Mode::Flexible;
    let hits = fixture
        .server
        .search(&fixture.identity, input)
        .await
        .unwrap()
        .lexical;
    assert_eq!(hits[0].id, "message-0", "exact before expanded terms");
    assert!(hits[0].lexical_match.is_none());
    let mut input = exact_query(&fixture, "idemp");
    input.match_mode = Mode::Flexible;
    let hits = fixture
        .server
        .search(&fixture.identity, input)
        .await
        .unwrap()
        .lexical;
    assert_eq!(hits[0].id, "message-0", "exact before newer prefix");
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_typing_search_takes_one_term_as_words_with_its_prefixes() {
    use crate::views::matching::{Kind, Mode};
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "idempotency redis4"),
    )
    .await
    .unwrap();
    let active = std::collections::BTreeSet::from([fixture.identity.node_id.clone()]);
    let typing = |text: &str| {
        let mut input = exact_query(&fixture, text);
        input.match_mode = Mode::Flexible;
        let active = active.clone();
        let store = fixture.store.clone();
        let identity = fixture.identity.clone();
        async move { store.search_typing(&identity, &input, &active).await }
    };
    // A half-typed single word reaches the same messages through its prefix,
    // ranked by words rather than scanned as a literal.
    let hits = typing("idemp").await.unwrap().lexical;
    assert!(!hits.is_empty());
    assert!(hits.iter().all(|hit| {
        hit.lexical_match
            .as_ref()
            .is_some_and(|e| e.kind == Kind::Prefix)
    }));
    for text in ["idempotency", "redis4", "redis4 idemp"] {
        assert!(!typing(text).await.unwrap().lexical.is_empty(), "{text}");
    }
    assert!(typing("zzqqxx").await.unwrap().lexical.is_empty());
    assert!(typing("  ").await.is_err(), "no words is a usage error");
    fixture.cleanup().await;
}

fn exact_query(fixture: &Fixture, text: &str) -> protocol::Search {
    let mut query = fixture.query();
    query.intent = crate::views::exact::Intent::ExactMention;
    query.query = text.into();
    query.vector.clear();
    query.generation.clear();
    query
}

async fn lexical(fixture: &Fixture, server: &Server, text: &str) -> usize {
    server
        .search(&fixture.identity, exact_query(fixture, text))
        .await
        .unwrap()
        .lexical
        .len()
}

#[tokio::test]
async fn qdrant_exact_search_follows_history_and_survives_recipe_changes() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    assert!(
        fixture
            .server
            .freshness(&fixture.identity)
            .await
            .unwrap()
            .nodes
            .is_empty()
    );
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "retained"),
    )
    .await
    .unwrap();
    assert_eq!(lexical(&fixture, &fixture.server, "retained").await, 2);
    // Recipe changes affect dense retrieval, not lexical documents.
    let other = fixture
        .store
        .clone()
        .with_build(crate::views::config::Build {
            max_embedding_chars: None,
            representations: crate::views::config::Representations::LexicalAndDense,
            dense_content: crate::views::config::DenseContent::AllVisible,
            retrieval_unit: crate::views::config::RetrievalUnit::Message,
            text_preparation: crate::views::config::TextPreparation::Preserve,
            embedding_text: crate::views::config::EmbeddingText::TitleAndDialogue,
        });
    other.select_views(&fixture.identity, true).await.unwrap();
    let switched = fixture.serve(other);
    assert_eq!(lexical(&fixture, &switched, "retained").await, 2);
    let artifacts = switched.freshness(&fixture.identity).await.unwrap().nodes[0]
        .artifacts
        .clone()
        .unwrap();
    assert_eq!(artifacts.lexical, State::Ready);
    assert_eq!(artifacts.dense, State::Stale);
    assert!(
        switched
            .search(&fixture.identity, fixture.query())
            .await
            .is_err(),
        "dense search fails closed for incompatible views"
    );
    fixture
        .store
        .select_views(&fixture.identity, true)
        .await
        .unwrap();
    // Edits replace documents in place; old text is no longer searchable.
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(2, "changed"),
    )
    .await
    .unwrap();
    assert_eq!(lexical(&fixture, &fixture.server, "changed").await, 2);
    assert_eq!(lexical(&fixture, &fixture.server, "retained").await, 0);
    let freshness = fixture.server.freshness(&fixture.identity).await.unwrap();
    assert!(freshness.nodes[0].lexical_current);
    assert!(freshness.nodes[0].views_current);
    fixture.cleanup().await;
}
