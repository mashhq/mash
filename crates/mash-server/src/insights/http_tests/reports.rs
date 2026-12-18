//! Definition and wording operations work through authenticated HTTP without Python.
use super::*;
use serde_json::{Value, json};
#[cfg(feature = "test-support")]
mod categories;
mod document_reads;
mod query;
mod retired;
#[cfg(feature = "test-support")]
mod sections;
#[cfg(feature = "test-support")]
mod writing;

async fn post(server: &Served, token: &str, protocol: u32, body: Value) -> Value {
    post_with_timeout(server, token, protocol, body, 30_000).await
}

async fn post_with_timeout(
    server: &Served,
    token: &str,
    protocol: u32,
    body: Value,
    deadline_ms: u32,
) -> Value {
    eprintln!(
        "Native report HTTP: protocol {protocol}, {}",
        body["operation"]
    );
    let response = client()
        .post(&server.url)
        // Let the service return its typed deadline refusal first.
        .timeout(Duration::from_millis(u64::from(deadline_ms) + 5_000))
        .header(
            mash_protocol::shared::client::analytics::RUNTIME_TIMEOUT_HEADER,
            deadline_ms.to_string(),
        )
        .bearer_auth(token)
        .header(
            mash_model::service_protocol::PROTOCOL_HEADER,
            protocol.to_string(),
        )
        .json(&body)
        .send()
        .await
        .unwrap_or_else(|error| panic!("{} request failed: {error}", body["operation"]));
    assert_eq!(response.status(), StatusCode::OK);
    response.json().await.unwrap()
}

fn protocols() -> [u32; 2] {
    [
        mash_model::service_protocol::PROTOCOL,
        mash_model::service_protocol::OLDEST_CLIENT,
    ]
}

#[tokio::test]
async fn native_document_http_lifecycle_preserves_revision_conflicts_for_both_clients() {
    let directory = tempfile::tempdir().unwrap();
    let mut configured = app();
    configured.insights_reports = Some(Arc::new(directory.path().to_path_buf()));
    let server = serve(configured, Probe::default()).await;
    for protocol in protocols() {
        let save = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"document",
            "request":{"action":"save","definition":{"name":"Review","time_zone":"UTC"}}}),
        )
        .await;
        assert_eq!(save["ok"], true, "{save}");
        let id = save["result"]["reports"][0]["id"].as_str().unwrap();
        let revision = save["result"]["reports"][0]["revision"].as_u64().unwrap();
        let get = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"document",
            "request":{"action":"get","id":id}}),
        )
        .await;
        assert_eq!(get["result"], save["result"]);
        let stale = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"document",
            "request":{"action":"delete","id":id,"expected_revision":revision+1}}),
        )
        .await;
        assert_eq!(stale["error"]["code"], "report_conflict", "{stale}");
        let prepared = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"document",
            "request":{"action":"prepare","id":id,"expected_revision":revision}}),
        )
        .await;
        assert_eq!(
            prepared["result"]["prepared"]["report"]["revision"],
            revision
        );
        let deleted = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"document",
            "request":{"action":"delete","id":id,"expected_revision":revision}}),
        )
        .await;
        assert_eq!(deleted["result"]["reports"], json!([]));
        let missing = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"document",
            "request":{"action":"get","id":id}}),
        )
        .await;
        assert_eq!(missing["error"]["code"], "report_not_found");
    }
}

#[tokio::test]
async fn native_document_month_needs_configured_storage_but_does_not_open_it() {
    let body = json!({"operation":"document","request":{"action":"month",
        "preset":{"month":"2026-12-01","time_zone":"Europe/Berlin"}}});
    let missing = serve(app(), Probe::default()).await;
    let result = post(&missing, "fixture-token", protocols()[0], body.clone()).await;
    assert_eq!(result["error"]["code"], "reports_unavailable");
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("configured-file");
    std::fs::write(&file, b"month is pure").unwrap();
    let mut configured = app();
    configured.insights_reports = Some(Arc::new(file.clone()));
    let server = serve(configured, Probe::default()).await;
    for protocol in protocols() {
        let result = post(&server, "fixture-token", protocol, body.clone()).await;
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(
            result["result"]["prepared"]["report"]["definition"]["name"],
            "Your month"
        );
    }
    assert_eq!(std::fs::read(file).unwrap(), b"month is pure");
    let refused = client().post(&server.url).json(&body).send().await.unwrap();
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn native_saved_question_http_keeps_wording_and_group_isolation_without_plans() {
    let directory = tempfile::tempdir().unwrap();
    let mut configured = app();
    configured.insights_reports = Some(Arc::new(directory.path().to_path_buf()));
    configured.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([
        (
            blake3::hash(b"fixture-token"),
            Identity {
                group_id: "first".into(),
                node_id: "machine".into(),
                generation: "fixture".into(),
                dimensions: 384,
            },
        ),
        (
            blake3::hash(b"other-token"),
            Identity {
                group_id: "second".into(),
                node_id: "machine".into(),
                generation: "fixture".into(),
                dimensions: 384,
            },
        ),
    ]));
    let server = serve(configured, Probe::default()).await;
    let list = json!({"operation":"saved_questions","request":{"action":"list"}});
    for protocol in protocols() {
        let id = "00000000000000000000000000000001";
        let question = json!({"id":id,"phrasings":["ΟΣ"],"saved_at":"2026-12-18T00:00:00Z",
            "saved_by":"person","steps":[{"retired":"never execute"}]});
        let saved = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"saved_questions",
            "request":{"action":"save","question":question}}),
        )
        .await;
        assert_eq!(saved["ok"], true, "{saved}");
        assert!(saved["result"]["questions"][0].get("steps").is_none());
        let duplicate = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"saved_questions",
            "request":{"action":"save","question":{"id":"00000000000000000000000000000002",
                "phrasings":["ος"],"saved_at":"later","saved_by":"agent"}}}),
        )
        .await;
        assert_eq!(duplicate["result"], saved["result"]);
        let hidden = post(&server, "other-token", protocol, list.clone()).await;
        assert_eq!(hidden["result"]["questions"], json!([]));
        let visible = post(&server, "fixture-token", protocol, list.clone()).await;
        assert_eq!(visible["result"], saved["result"]);
        let deleted = post(
            &server,
            "fixture-token",
            protocol,
            json!({"operation":"saved_questions",
            "request":{"action":"delete","id":id}}),
        )
        .await;
        assert_eq!(deleted["result"]["questions"], json!([]));
    }
    let invalid = post(
        &server,
        "fixture-token",
        protocols()[0],
        json!({"operation":"saved_questions",
        "request":["list"]}),
    )
    .await;
    assert_eq!(invalid["error"]["code"], "invalid_request");
}
