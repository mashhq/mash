use mash_app::provider::Provider;
use mash_silver::test_support::opencode::fixture;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL, Qdrant, and explicitly installed MASH_TEST_MODELS_DIR"]
async fn core_indexes_searches_and_views_native_opencode_threads() {
    use mash_app::core::{IndexRequest, Operation, Paths, Request, Response};
    let directory = tempfile::tempdir().unwrap();
    let history = directory.path().join("opencode.db");
    let _upstream = fixture(&history);
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let service =
        mash_server::test_support::Service::start_with_models(directory.path(), &models).await;
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        toml::to_string(&toml::toml! {
            version=1
            providers={opencode={roots=[(history.to_str().unwrap())]}}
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
    let Response::Search(response) = mash_app::core::execute(Request {
        paths: paths.clone(),
        operation: Operation::Search {
            fusion: mash_app::views::config::FusionOverrides::default(),
            ranking: None,
            vector_search: None,
            diagnostics: false,
            query: "cbioportal importer".into(),
            intent: None,
            limit: Some(5),
            offset: 0,
            unit: Some(mash_app::search_results::SearchUnit::Chats),
            filters: Box::new(mash_app::search_filter::Selection {
                provider: vec![Provider::Opencode],
                ..Default::default()
            }),
        },
    })
    .await
    .unwrap() else {
        panic!("search response")
    };
    let mash_app::search_results::Results::Chats(threads) = response.results else {
        panic!("chats")
    };
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].provider, Provider::Opencode);
    assert_eq!(
        threads[0].metadata.repository.as_deref(),
        Some("/work/repository")
    );
    let Response::View(view) = mash_app::core::execute(Request {
        paths,
        operation: Operation::View {
            id: threads[0].matches[0].message_id.clone(),
            context: 5,
            node: None,
        },
    })
    .await
    .unwrap() else {
        panic!("view response")
    };
    assert_eq!(view.messages.len(), 5);
    assert!(
        view.messages
            .iter()
            .any(|m| m.content.contains("toolmarker"))
    );
    service.cleanup().await;
}
