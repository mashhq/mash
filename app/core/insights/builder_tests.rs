//! Builder operations use the existing configured service and strict envelopes.
use super::{Request, Response, run};
use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Calls {
    requests: Vec<Value>,
}

async fn query(State(calls): State<Arc<Mutex<Calls>>>, Json(input): Json<Value>) -> Json<Value> {
    calls.lock().unwrap().requests.push(input.clone());
    Json(json!({
        "version": 1,
        "result": {
            "columns": [{"name":"agent","type":"TEXT"},{"name":"prompts","type":"INT8"}],
            "rows": [["opencode",3]],
            "truncated": false,
            "warnings": [],
            "provenance": {
                "source_revision":"fixture-revision", "sources":[],
                "sql":"SELECT agent, count(*) AS prompts FROM messages GROUP BY agent",
                "parameters":{}, "executed_at":"2026-12-06T00:00:00Z",
                "scope":input["selection"], "excluded_undated_messages":0
            }
        },
        "timing_ms":{"queue":1.0,"database":2.0,"total":4.0},
        "advice":[{"code":"fixture","message":"Test guidance"}]
    }))
}

#[tokio::test]
async fn analytics_builder_query_uses_the_service_and_preserves_chart_ready_results() {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("node.toml");
    std::fs::write(&path, format!(
        "version=1\nproviders={{}}\n[server]\napi_url=\"http://{address}\"\ngroup_id=\"personal\"\nnode_id=\"desktop\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n"
    )).unwrap();
    let configuration = crate::config::load(Some(&path)).unwrap();
    let app = Router::new()
        .route("/v1/analytics/builder/query", post(query))
        .with_state(calls.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let request = json!({
        "operation":"builder_query",
        "request":{
            "version":1, "nodes":["laptop"],
            "selection":{"start":1000,"end":2000,"projects":["mash"]},
            "measures":[{"name":"prompts"}], "group_by":["agent"]
        }
    });
    let response = run(&configuration, serde_json::from_value(request).unwrap())
        .await
        .unwrap();
    let Response::BuilderQuery(answer) = response else {
        panic!("expected builder response")
    };
    let encoded = serde_json::to_value(&answer).unwrap();
    assert_eq!(encoded["result"]["rows"], json!([["opencode", 3]]));
    assert_eq!(
        encoded["result"]["provenance"]["source_revision"],
        "fixture-revision"
    );
    assert_eq!(
        encoded["result"]["provenance"]["scope"]["projects"],
        json!(["mash"])
    );
    assert_eq!(encoded["timing_ms"]["database"], 2.0);
    assert_eq!(encoded["advice"][0]["code"], "fixture");
    assert!(encoded["result"]["visualization"].is_null());
    let calls = calls.lock().unwrap();
    assert_eq!(calls.requests.len(), 1);
    assert_eq!(calls.requests[0]["nodes"], json!(["laptop"]));
    assert_eq!(calls.requests[0]["selection"]["end"], 2000);
    assert_eq!(calls.requests[0]["measures"][0]["name"], "prompts");
    assert!(calls.requests[0].get("sql").is_none());
    server.abort();
}

#[test]
fn analytics_builder_operations_reject_unknown_fields_and_keep_sql_requests() {
    let inspect: Request = serde_json::from_value(json!({
        "operation":"builder_inspect", "version":1,
        "measures":[{"name":"prompts"}]
    }))
    .unwrap();
    assert!(matches!(inspect, Request::BuilderInspect(_)));
    assert!(matches!(
        serde_json::from_value::<Request>(json!({"operation":"builder_catalog"})).unwrap(),
        Request::BuilderCatalog
    ));
    assert!(
        serde_json::from_value::<Request>(json!({
            "operation":"builder_query", "request":{"version":1,"sql":"DELETE FROM messages"}
        }))
        .is_err()
    );
    assert!(matches!(
        serde_json::from_value::<Request>(json!({
            "operation":"query","sql":"SELECT 1","chart":null
        }))
        .unwrap(),
        Request::Query(_)
    ));
}

#[test]
fn analytics_builder_documented_requests_compile_and_validate_charts() {
    let examples = include_str!("../../../plugins/mash/skills/analyze/references/queries.md");
    let mut count = 0;
    for block in examples.split("```json\n").skip(1) {
        let json = block.split("```").next().unwrap();
        let query: super::builder::Query = serde_json::from_str(json).unwrap();
        crate::analytics::builder::compile(&query.request).unwrap();
        if let Some(chart) = query.chart {
            chart.validate().unwrap();
        }
        count += 1;
    }
    assert_eq!(count, 8);
}

#[tokio::test]
async fn analytics_builder_byte_budget_includes_envelope_and_keeps_chart_rows_consistent() {
    let Json(value) = query(State(Arc::default()), Json(json!({}))).await;
    let mut response: super::builder::Response = serde_json::from_value(value).unwrap();
    response.result.rows = (0..100)
        .map(|index| {
            vec![
                super::Scalar::Text(format!("agent-{index}")),
                super::Scalar::Integer(index),
            ]
        })
        .collect();
    response.result.visualization = Some(
        serde_json::from_value(json!({
            "type":"bar", "x":"agent", "y":"prompts"
        }))
        .unwrap(),
    );
    response.result.vega_lite =
        Some(serde_json::from_value(json!({"data": "large".repeat(500)})).unwrap());
    let expected_first = response.result.rows[0].clone();
    let expected_provenance = serde_json::to_value(&response.result.provenance).unwrap();
    response.enforce_byte_limit(1024).unwrap();
    assert!(crate::analytics::encoded_size(&response).unwrap() <= 1024);
    assert!(response.result.truncated);
    assert_ne!(response.result.rows, Vec::<Vec<super::Scalar>>::new());
    assert_eq!(response.result.rows[0], expected_first);
    assert!(response.result.vega_lite.is_none());
    assert!(response.result.visualization.is_some());
    assert_eq!(
        serde_json::to_value(&response.result.provenance).unwrap(),
        expected_provenance
    );
    assert!(response.enforce_byte_limit(32).is_err());
}
