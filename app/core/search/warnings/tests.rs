use super::*;
use crate::core::{Operation, Paths, Request, Response};
use axum::{
    Json, Router,
    http::StatusCode,
    routing::{get, post},
};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn freshness() -> shared::Freshness {
    serde_json::from_value(json!({"group_id":"group", "nodes":[
        {"node_id":"good", "instance":"good", "revision":1, "chats":1, "messages":1, "source_silver":{"revision":1,"interpretation_version":4,"completeness":"complete","rejected_sources":0}},
        {"node_id":"bad", "instance":"bad", "revision":1, "chats":1, "messages":1, "source_silver":{"revision":1,"interpretation_version":4,"completeness":"incomplete","rejected_sources":1}}
    ]})).unwrap()
}

#[test]
fn coverage_warnings_respect_boolean_machine_filters() {
    let freshness = freshness();
    for (filter, count) in [
        (Filter::All(Vec::new()), 1),
        (Filter::Node(vec!["good".into()]), 0),
        (Filter::Node(vec!["bad".into()]), 1),
        (Filter::Not(Box::new(Filter::Node(vec!["bad".into()]))), 0),
        (
            Filter::Any(vec![
                Filter::Node(vec!["good".into()]),
                Filter::Node(vec!["bad".into()]),
            ]),
            1,
        ),
    ] {
        let warnings = messages(&freshness, &filter);
        assert_eq!(warnings.len(), count);
        for warning in warnings {
            assert!(warning.contains("1 rejected sources") && warning.contains("mash index"));
        }
    }
}

#[tokio::test]
async fn search_continues_when_coverage_fails_and_disabled_warnings_skip_lookup() {
    let root = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let lookups = Arc::new(AtomicUsize::new(0));
    let counted = lookups.clone();
    let router = Router::new()
        .route(
            "/v1/freshness",
            get(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                async { StatusCode::SERVICE_UNAVAILABLE }
            }),
        )
        .route(
            "/v1/search",
            post(|| async { Json(json!({"lexical":[],"semantic":[],"documents":[]})) }),
        )
        .route(
            "/v1/search/typing",
            post(|| async { Json(json!({"lexical":[],"semantic":[],"documents":[]})) }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let config = root.path().join("node.toml");
    for enabled in [true, false] {
        std::fs::write(&config, format!("version=1\nproviders={{}}\n[views.query]\nfreshness_warnings={enabled}\n[server]\napi_url='http://{address}'\ngroup_id='group'\nnode_id='good'\ntoken_env='PATH'\n")).unwrap();
        let before = lookups.load(Ordering::SeqCst);
        for operation in [
            Operation::Search {
                query: "cache".into(),
                intent: None,
                limit: None,
                offset: 0,
                unit: None,
                fusion: crate::views::config::FusionOverrides::default(),
                ranking: None,
                vector_search: None,
                diagnostics: false,
                filters: Box::default(),
            },
            Operation::LiveSearch {
                query: "cache".into(),
                limit: None,
                filters: Box::default(),
            },
        ] {
            let response = crate::core::execute(Request {
                paths: Paths {
                    config: Some(config.clone()),
                    db: None,
                    models_dir: Some(root.path().join("absent-models")),
                },
                operation,
            })
            .await
            .unwrap();
            let Response::Search(response) = response else {
                panic!("search")
            };
            assert_eq!(response.freshness_warnings.len(), usize::from(enabled));
            assert!(
                matches!(response.results, crate::search_results::Results::Chats(chats) if chats.is_empty())
            );
        }
        assert_eq!(
            lookups.load(Ordering::SeqCst) - before,
            if enabled { 2 } else { 0 }
        );
    }
    assert!(!root.path().join("absent-models").exists());
    server.abort();
}
