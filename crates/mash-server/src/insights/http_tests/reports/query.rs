//! A transient service-query result is checked, returned and never persisted.
use super::*;

#[tokio::test]
async fn native_report_http_inspection_and_query_refresh_preserve_exact_values_without_python() {
    let directory = tempfile::tempdir().unwrap();
    let mut configured = app(None);
    configured.insights_reports = Some(Arc::new(directory.path().to_path_buf()));
    let server = serve(configured, Probe::default()).await;
    for protocol in protocols() {
        let saved = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"report",
            "request":{"action":"save","definition":{"name":"Values","sql":"SELECT 1"}}}),
        )
        .await;
        assert_eq!(saved["ok"], true, "{saved}");
        let id = saved["result"]["reports"][0]["id"].as_str().unwrap();
        let revision = saved["result"]["reports"][0]["revision"].as_u64().unwrap();
        let path = directory
            .path()
            .join(blake3::hash(b"chart-fixture").to_hex().as_str())
            .join(format!("{id}.json"));
        let original = std::fs::read(&path).unwrap();
        let action = json!({"action":"refresh","id":id,"expected_revision":revision});
        let inspected = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"report_inspect",
            "request":action}),
        )
        .await;
        assert_eq!(inspected["ok"], true, "{inspected}");
        let query = &inspected["result"]["resolved_query"];
        let result = json!({"columns":[{"name":"n","type":"NUMERIC"}],
            "rows":[[9_007_199_254_740_993_i64],["1.0000000000000000001"]],
            "provenance":{"source_revision":"fixture-revision","sources":[],
                "sql":query["sql"],"parameters":query["parameters"],"scope":query["selection"],
                "executed_at":"descriptive"}});
        let body = json!({"operation":"report","request":action,
            "resolved_revision":revision,"resolved_query":query,"query_result":result});
        let refreshed = post(&server, "fixture-token", protocol, body.clone()).await;
        assert_eq!(refreshed["ok"], true, "{refreshed}");
        assert_eq!(
            refreshed["result"]["reports"][0]["result"]["rows"],
            result["rows"]
        );
        assert_eq!(refreshed["result"]["reports"][0]["needs_refresh"], false);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let mut forged = body;
        forged["query_result"]["provenance"]["sql"] = json!("SELECT other");
        let refused = post(&server, "fixture-token", protocol, forged).await;
        assert_eq!(refused["error"]["code"], "result_mismatch", "{refused}");
        let read = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"report",
            "request":{"action":"get","id":id}}),
        )
        .await;
        assert_eq!(read["result"]["reports"][0]["result"], Value::Null);
        assert_eq!(read["result"]["reports"][0]["needs_refresh"], true);
        let deleted = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"report",
            "request":{"action":"delete","id":id,"expected_revision":revision}}),
        )
        .await;
        assert_eq!(deleted["result"]["deleted"], id);
    }
}
