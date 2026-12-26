use mash_app::provider::Provider;
use mash_ingest::{
    cursor::Format,
    test_support::cursor::{fixture, path},
};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL, Qdrant, and explicitly installed MASH_TEST_MODELS_DIR"]
async fn core_retrieves_native_cursor_threads_with_archived_requests_and_project_filters() {
    use mash_app::core::{IndexRequest, Operation, Paths, Request, Response};
    for format in [Format::Agent, Format::Ide] {
        let dir = tempfile::tempdir().unwrap();
        let (path, _connection) = match format {
            Format::Agent => {
                let path = path(dir.path());
                let connection = fixture(&path);
                (path, connection)
            }
            Format::Ide => {
                let path = dir.path().join("User/globalStorage/state.vscdb");
                let connection = mash_ingest::test_support::cursor_ide::fixture(&path);
                (path, connection)
            }
            Format::WorkspaceState => unreachable!("holds no chats to retrieve"),
            Format::Grok => unreachable!("read by the grok provider"),
        };
        assert!(path.exists());
        let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
        let service =
            mash_server::test_support::Service::start_with_models(dir.path(), &models).await;
        let config = dir.path().join("config.toml");
        std::fs::write(
            &config,
            toml::to_string(&toml::toml! {
                version=1
                providers={cursor={roots=[(dir.path().to_str().unwrap())]}}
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
            config: Some(config.clone()),
            models_dir: Some(models),
        };
        mash_app::core::execute(Request {
            paths: paths.clone(),
            operation: Operation::Index(IndexRequest::default()),
        })
        .await
        .unwrap();
        for query in ["cbioportal importer", "structural variants"] {
            for unit in [
                mash_app::search_results::SearchUnit::Chats,
                mash_app::search_results::SearchUnit::Messages,
            ] {
                let Response::Search(response) = mash_app::core::execute(Request {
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
                        unit: Some(unit),
                        filters: Box::new(mash_app::search_filter::Selection {
                            provider: vec![Provider::Cursor],
                            project: vec!["/work/cbioportal".into()],
                            repository: if format == Format::Ide {
                                vec!["/work/cbioportal".into()]
                            } else {
                                Vec::new()
                            },
                            ..Default::default()
                        }),
                    },
                })
                .await
                .unwrap() else {
                    panic!("search")
                };
                match response.results {
                    mash_app::search_results::Results::Chats(threads) => {
                        assert_eq!(threads.len(), 1);
                        assert_eq!(threads[0].provider, Provider::Cursor);
                    }
                    mash_app::search_results::Results::Messages(messages) => {
                        assert!(!messages.is_empty());
                        assert!(messages.iter().all(|m| m.provider == Provider::Cursor));
                    }
                }
            }
        }
        service.cleanup().await;
    }
}
