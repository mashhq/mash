use mash_app::provider::Provider;
use std::fs;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL, Qdrant, and explicitly installed MASH_TEST_MODELS_DIR"]
async fn core_retrieves_native_codex_completed_and_mixed_dialogue() {
    use mash_app::core::{IndexRequest, Operation, Paths, Request, Response};
    use mash_app::search_results::{Results, SearchUnit};
    for fixture in [
        include_str!("../../../../../fixtures/codex-native-lifecycle-only-0.159.2.jsonl"),
        include_str!("../../../../../fixtures/codex-native-migration-0.159.2.jsonl"),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let history = directory.path().join("session.jsonl");
        fs::write(&history, fixture).unwrap();
        let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
        let service =
            mash_server::test_support::Service::start_with_models(directory.path(), &models).await;
        let config = directory.path().join("config.toml");
        std::fs::write(
            &config,
            toml::to_string(&toml::toml! {
                version=1
                providers={codex={roots=[(history.to_str().unwrap())]}}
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
        for unit in [SearchUnit::Messages, SearchUnit::Chats] {
            let Response::Search(response) = mash_app::core::execute(Request {
                paths: paths.clone(),
                operation: Operation::Search {
                    fusion: mash_app::views::config::FusionOverrides::default(),
                    ranking: None,
                    vector_search: None,
                    diagnostics: false,
                    query: "cbioportal conversations".into(),
                    intent: None,
                    limit: Some(5),
                    offset: 0,
                    unit: Some(unit),
                    filters: Box::new(mash_app::search_filter::Selection {
                        provider: vec![Provider::Codex],
                        project: vec!["/synthetic/mash".into()],
                        role: vec![mash_app::role::Role::User],
                        ..Default::default()
                    }),
                },
            })
            .await
            .unwrap() else {
                panic!("search response")
            };
            let id = match response.results {
                Results::Messages(messages) => {
                    assert_eq!(messages.len(), 2);
                    assert_ne!(messages[0].id, messages[1].id);
                    messages[0].id.clone()
                }
                Results::Chats(threads) => {
                    assert_eq!(threads.len(), 1);
                    assert_eq!(threads[0].provider, Provider::Codex);
                    assert_eq!(
                        threads[0].metadata.project.as_deref(),
                        Some("/synthetic/mash")
                    );
                    threads[0].matches[0].message_id.clone()
                }
            };
            let Response::View(view) = mash_app::core::execute(Request {
                paths: paths.clone(),
                operation: Operation::View {
                    id,
                    context: 4,
                    node: None,
                },
            })
            .await
            .unwrap() else {
                panic!("view response")
            };
            assert_eq!(view.messages.len(), 4);
        }
        service.cleanup().await;
    }
}
