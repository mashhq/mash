//! Supplied categories and saved refreshes use the same authorized canonical data.
use super::*;
use axum::extract::FromRequestParts;
use mash_protocol::analytics::SourceQuery;

fn batch(prepared: &Value) -> Value {
    let vectors: Vec<_> = ["units", "guidance"]
        .into_iter()
        .flat_map(|key| prepared[key].as_array().unwrap())
        .map(|unit| json!({"fingerprint":unit["fingerprint"],"values":[1.0,0.0]}))
        .collect();
    assert!(vectors.len() >= 3, "a chat, a category and focus guidance");
    json!({"vectors":vectors,"dimensions":2,"recipe":"synthetic-category-recipe",
        "model":"synthetic-category-model","device":"synthetic-device"})
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant endpoints"]
async fn native_categories_and_saved_refresh_use_canonical_history_for_both_clients() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = crate::test_support::Service::start(directory.path()).await;
    fixture.seed(&sections::chat()).await;
    let root = tempfile::tempdir().unwrap();
    let mut application = app(None);
    application.store = fixture.store.clone();
    application.insights_reports = Some(Arc::new(root.path().to_path_buf()));
    application.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
        blake3::hash(b"fixture-token"),
        fixture.identity.clone(),
    )]));
    let (mut parts, ()) = axum::http::Request::new(()).into_parts();
    let asking = crate::usage::Asking::from_request_parts(&mut parts, &())
        .await
        .unwrap();
    let dataset = crate::insights::source::read(
        &application,
        &fixture.identity,
        None,
        asking,
        &SourceQuery {
            nodes: Some(vec!["machine".into()]),
            selection: None,
        },
    )
    .await
    .unwrap_or_else(|error| panic!("{}", error.1.error.message));
    let server = serve(application, Probe::default()).await;
    let mut requests = Vec::new();
    for protocol in protocols() {
        let (direct, refresh) = journey(
            &server,
            root.path(),
            &fixture.identity.group_id,
            &dataset,
            protocol,
        )
        .await;
        requests.push((protocol, direct, refresh));
    }
    assert!(
        fixture
            .store
            .forget(
                &fixture.identity,
                mash_protocol::shared::protocol::Forget {
                    id: "native-section".into(),
                    node_id: None,
                }
            )
            .await
            .unwrap()
            .forgotten
    );
    for (protocol, direct, refresh) in requests {
        for request in [direct, refresh] {
            let refused = post(&server, "fixture-token", protocol, request).await;
            assert_eq!(refused["error"]["code"], "source_changed", "{refused}");
        }
    }
    fixture.cleanup().await;
}

async fn journey(
    server: &Served,
    root: &std::path::Path,
    group: &str,
    dataset: &mash_protocol::analytics::Dataset,
    protocol: u32,
) -> (Value, Value) {
    let mut analysis = json!({"action":"prepare","controls":{
        "categories":[{"id":"indexing","name":"Indexing","description":"indexing stall"}],
        "focus":{"description":"indexing","min_similarity":0.5}}});
    let prepared = post(
        server,
        "fixture-token",
        protocol,
        json!({"operation":"analysis","dataset":dataset,"request":analysis}),
    )
    .await;
    assert_eq!(prepared["ok"], true, "{prepared}");
    let embeddings = batch(&prepared["result"]);
    analysis["action"] = json!("topics");
    let direct = json!({"operation":"analysis","dataset":dataset,
        "request":analysis,"embedding_batch":embeddings});
    let result = post(server, "fixture-token", protocol, direct.clone()).await;
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["result"]["coverage"]["analysed_units"], 1);
    assert_eq!(result["result"]["topics"][0]["id"], "indexing");
    assert_eq!(result["result"]["topic_weights"]["indexing"], json!([1.0]));
    assert_eq!(
        result["result"]["provenance"]["source_revision"],
        dataset.source_revision
    );
    let mut forged = direct.clone();
    forged["dataset"]["messages"][0]["content"] = json!("Forged indexing evidence.");
    let refused = post(server, "fixture-token", protocol, forged).await;
    assert_eq!(refused["error"]["code"], "invalid_dataset", "{refused}");
    let saved = post(server, "fixture-token", protocol, json!({"operation":"report",
        "request":{"action":"save","definition":{"name":"Indexing categories","analysis":analysis,
        "analysis_presentation":{"labels":[{"signature":"category:indexing","label":"My category"}]}}}})).await;
    assert_eq!(saved["ok"], true, "{saved}");
    let id = saved["result"]["reports"][0]["id"].as_str().unwrap();
    let revision = saved["result"]["reports"][0]["revision"].as_u64().unwrap();
    let path = root
        .join(blake3::hash(group.as_bytes()).to_hex().as_str())
        .join(format!("{id}.json"));
    let original = std::fs::read(&path).unwrap();
    let action = json!({"action":"refresh","id":id,"expected_revision":revision});
    let inspected = post(
        server,
        "fixture-token",
        protocol,
        json!({"operation":"report_inspect","request":action}),
    )
    .await;
    assert_eq!(inspected["ok"], true, "{inspected}");
    let refresh = json!({"operation":"report","request":action,"dataset":dataset,
        "embedding_batch":embeddings,"resolved_revision":revision,
        "resolved_analysis":inspected["result"]["resolved_analysis"]});
    let refreshed = post(server, "fixture-token", protocol, refresh.clone()).await;
    assert_eq!(refreshed["ok"], true, "{refreshed}");
    let report = &refreshed["result"]["reports"][0];
    assert_eq!(report["needs_refresh"], false);
    assert_eq!(report["result"]["topics"][0]["label"], "Indexing");
    assert_eq!(
        report["result"]["charts"]["summary"]["rows"][0][1],
        "My category"
    );
    assert_eq!(report["result"]["topic_weights"]["indexing"], json!([1.0]));
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "only the definition is stored"
    );
    (direct, refresh)
}
