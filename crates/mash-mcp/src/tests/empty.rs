//! An initialized service can answer before its first canonical source arrives.
#[tokio::test]
#[ignore = "service-level: requires disposable PostgreSQL and Qdrant (MASH_TEST_*); run via just test-mcp-service"]
async fn empty_service_answers_literal_word_and_typing_searches() {
    let root = tempfile::tempdir().unwrap();
    let service = mash_server::test_support::Service::start(root.path()).await;
    let config = root.path().join("node.toml");
    std::fs::write(&config, service.configuration()).unwrap();
    let configuration = crate::config::load(Some(&config)).unwrap();
    let server = configuration.shared.as_ref().unwrap();
    let status = crate::shared::freshness(server).await.unwrap();
    assert!(status.nodes.is_empty());
    for (endpoint, query) in [
        (crate::shared::client::Endpoint::Search, "literalneedle"),
        (
            crate::shared::client::Endpoint::Search,
            "several query words",
        ),
        (crate::shared::client::Endpoint::SearchTyping, "pref"),
    ] {
        let input = crate::shared::protocol::Search {
            intent: crate::views::exact::Intent::ExactMention,
            match_mode: crate::views::matching::Mode::Strict,
            unit: crate::search_results::SearchUnit::Messages,
            query: query.into(),
            vector_policy: None,
            vector: Vec::new(),
            generation: String::new(),
            provider: None,
            days: None,
            exclude_self: false,
            filter: None,
        };
        let result: crate::shared::protocol::Candidates =
            crate::shared::client::post(server, endpoint, &input)
                .await
                .unwrap();
        assert!(result.lexical.is_empty());
        assert!(result.semantic.is_empty());
        assert!(result.documents.is_empty());
    }
    assert!(
        crate::shared::freshness(server)
            .await
            .unwrap()
            .nodes
            .is_empty()
    );
    service.cleanup().await;
}
