use crate::core::{self, Operation, Paths, Request};
use axum::{Json, Router};

#[tokio::test]
async fn shared_lexical_capabilities_reject_hybrid_before_model_admission() {
    let root = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = Router::new().route(
        "/v1/freshness",
        axum::routing::get(|| async {
            Json(crate::test_support::vector::freshness(
                &serde_json::to_value(crate::views::config::Build {
                    representations: crate::views::config::Representations::LexicalOnly,
                    ..Default::default()
                })
                .unwrap(),
            ))
        }),
    );
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let config = root.path().join("node.toml");
    let database = root.path().join("absent.sqlite3");
    let models = root.path().join("absent-models");
    std::fs::write(&config, format!("version=1\nproviders={{}}\n[server]\ngroup_id='group'\nnode_id='node'\napi_url='http://{address}'\ntoken_env='HOME'\n")).unwrap();
    let request = Request {
        paths: Paths {
            config: Some(config),
            db: Some(database.clone()),
            models_dir: Some(models.clone()),
        },
        operation: Operation::Search {
            query: "needle".into(),
            intent: Some(crate::views::exact::Intent::RelatedDiscussion),
            limit: None,
            offset: 0,
            unit: None,
            fusion: crate::views::config::FusionOverrides::default(),
            ranking: None,
            vector_search: None,
            diagnostics: false,
            filters: Box::default(),
        },
    };
    let capacity = tokio::sync::Semaphore::new(0);
    let error = tokio::time::timeout(
        crate::test_support::HANG_GUARD,
        core::execute_with_model_limit(request, &capacity),
    )
    .await
    .unwrap()
    .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::Usage);
    assert!(!database.exists() && !models.exists());
    server.abort();
}
