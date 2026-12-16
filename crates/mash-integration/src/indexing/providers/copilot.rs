use mash_app::provider::Provider;
use mash_ingest::test_support::copilot::{fixture, write};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL, Qdrant, and explicitly installed MASH_TEST_MODELS_DIR"]
async fn core_retrieves_native_copilot_prose_with_real_models() {
    use mash_app::core::{IndexRequest, Operation, Paths, Request, Response};
    let dir = tempfile::tempdir().unwrap();
    let history = dir.path().join("events.jsonl");
    write(&history, &fixture());
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let service = mash_server::test_support::Service::start_with_models(dir.path(), &models).await;
    let config = dir.path().join("config.toml");
    std::fs::write(
        &config,
        toml::to_string(&toml::toml! {
            version=1
            providers={copilot={roots=[(history.to_str().unwrap())]}}
            index={all_history=true}
            server={
                api_url=(service.url.as_str()),
                group_id=(service.identity.group_id.as_str()),
                node_id=(service.identity.node_id.as_str()),
                token_env="MASH_TEST_API_TOKEN"
            }
        })
        .unwrap(),
    )
    .unwrap();
    let paths = Paths {
        config: Some(config),
        models_dir: Some(models),
    };
    mash_app::core::execute(Request {
        paths: paths.clone(),
        operation: Operation::Index(IndexRequest::default()),
    })
    .await
    .unwrap();
    for query in ["cbioportal importer", "structural variants"] {
        let Response::Search(search) = mash_app::core::execute(Request {
            paths: paths.clone(),
            operation: Operation::Search {
                fusion: mash_app::views::config::FusionOverrides::default(),
                ranking: None,
                vector_search: None,
                diagnostics: false,
                query: query.into(),
                intent: None,
                limit: Some(5),
                offset: 0,
                unit: Some(mash_app::search_results::SearchUnit::Chats),
                filters: Box::new(mash_app::search_filter::Selection {
                    provider: vec![Provider::Copilot],
                    ..Default::default()
                }),
            },
        })
        .await
        .unwrap() else {
            panic!("search")
        };
        let mash_app::search_results::Results::Chats(threads) = search.results else {
            panic!("chats")
        };
        assert_eq!(threads.len(), 1, "{query}");
        assert_eq!(threads[0].provider, Provider::Copilot);
    }
    service.cleanup().await;
}
