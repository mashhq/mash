use mash_app::core::{IndexRequest, Operation, Paths, Request, Response};
use mash_app::provider::Provider;
use mash_silver::antigravity::fixture::write;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL, Qdrant, and explicitly installed MASH_TEST_MODELS_DIR"]
async fn core_searches_native_antigravity_messages_and_threads_with_real_models() {
    let dir = tempfile::tempdir().unwrap();
    let source = write(dir.path());
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let service = mash_server::test_support::Service::start_with_models(dir.path(), &models).await;
    let config = dir.path().join("config.toml");
    std::fs::write(
        &config,
        toml::to_string(&toml::toml! {
            version=1
            providers={antigravity={roots=[(source.to_str().unwrap())]}}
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
    for unit in [
        mash_app::search_results::SearchUnit::Messages,
        mash_app::search_results::SearchUnit::Chats,
    ] {
        let Response::Search(result) = mash_app::core::execute(Request {
            paths: paths.clone(),
            operation: Operation::Search {
                fusion: mash_app::views::config::FusionOverrides::default(),
                ranking: None,
                vector_search: None,
                diagnostics: false,
                query: "cbioportal study filters".into(),
                intent: None,
                limit: Some(5),
                offset: 0,
                unit: Some(unit),
                filters: Box::new(mash_app::search_filter::Selection {
                    provider: vec![Provider::Antigravity],
                    ..Default::default()
                }),
            },
        })
        .await
        .unwrap() else {
            panic!("search result")
        };
        match result.results {
            mash_app::search_results::Results::Messages(messages) => {
                assert!(!messages.is_empty());
                assert!(messages.iter().all(|m| m.provider == Provider::Antigravity));
            }
            mash_app::search_results::Results::Chats(threads) => {
                assert_eq!(threads.len(), 1);
                assert_eq!(threads[0].provider, Provider::Antigravity);
            }
        }
    }
    service.cleanup().await;
}
