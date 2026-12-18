//! Prepare reads authorized canonical history without a numerical runtime.
use super::*;
use mash_model::service_protocol::{OLDEST_CLIENT, PROTOCOL, PROTOCOL_HEADER};
use mash_protocol::analytics::{Dataset, Selection, SourceQuery, Text};
use serde_json::{Value, json};

async fn runtime(service: &Service, token: &str, version: u32, body: &Value) -> Value {
    let response = service
        .request(reqwest::Method::POST, "analytics/runtime", token)
        .header(PROTOCOL_HEADER, version)
        .header(mash_model::caller::CALL_HEADER, "prepare-fixture")
        .header(mash_model::caller::KIND_HEADER, "mcp")
        .header(mash_model::caller::CLIENT_HEADER, "codex")
        .json(body)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.json().await.unwrap()
}

fn request() -> Value {
    json!({"operation":"analysis","request":{"action":"prepare",
        "limits":{"max_response_bytes":1024}}})
}

async fn source(service: &Service, version: u32, selection: Option<Selection>) -> Value {
    let response = service
        .request(reqwest::Method::POST, "analytics/source", FIRST)
        .header(PROTOCOL_HEADER, version)
        .json(&SourceQuery {
            nodes: None,
            selection,
        })
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.json().await.unwrap()
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_insights_prepare_uses_canonical_data_for_current_client() {
    canonical_client(PROTOCOL).await;
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_insights_prepare_uses_canonical_data_for_previous_client() {
    canonical_client(OLDEST_CLIENT).await;
}

async fn canonical_client(version: u32) {
    let service = Service::start();
    ingestion::seed(&service).await;
    {
        eprintln!("Prepare protocol {version}: direct canonical read");
        let body = request();
        let direct = runtime(&service, SECOND, version, &body).await;
        assert_eq!(direct["ok"], true, "{direct}");
        assert_eq!(direct["result"]["kind"], "prepare");
        assert_eq!(direct["result"]["units"].as_array().unwrap().len(), 1);
        assert!(
            direct["result"]["units"][0]["content"]
                .as_str()
                .unwrap()
                .contains("Please preserve the complete history.")
        );
        // Prepare historically ignores this request field. The independent
        // transport cap still applies to the complete envelope.
        assert!(serde_json::to_vec(&direct).unwrap().len() > 1024);
        for projection in [None, Some(Text::User), Some(Text::Dialogue)] {
            eprintln!("Prepare protocol {version}: source projection {projection:?}");
            let selection = projection.map(|text| Selection {
                text: Some(text),
                ..Selection::default()
            });
            let data = source(&service, version, selection).await;
            let mut legacy = body.clone();
            if matches!(projection, Some(Text::Dialogue)) {
                legacy["request"]["text"] = "dialogue".into();
            }
            legacy["dataset"] = data.clone();
            let result = runtime(&service, SECOND, version, &legacy).await;
            assert_eq!(result["ok"], true, "{result}");
            if matches!(projection, Some(Text::Dialogue)) {
                assert!(
                    result["result"]["units"][0]["content"]
                        .as_str()
                        .unwrap()
                        .contains("The canonical service retains it.")
                );
            } else {
                assert_eq!(result["result"]["units"], direct["result"]["units"]);
            }
            // These omissions are the old DTO's actual defaults. Nondefault
            // content, identity, counters and descriptive metadata stay intact.
            if projection.is_none() {
                let dataset = legacy["dataset"].as_object_mut().unwrap();
                dataset.remove("format_version");
                for name in ["warnings", "memories", "evidence", "tool_calls"] {
                    if dataset.get(name) == Some(&json!([])) {
                        dataset.remove(name);
                    }
                }
                for source in dataset["sources"].as_array_mut().unwrap() {
                    source.as_object_mut().unwrap().remove("coverage");
                }
                let omitted = runtime(&service, SECOND, version, &legacy).await;
                assert_eq!(omitted["ok"], true, "{omitted}");
                assert_eq!(omitted["result"], result["result"]);
            }
        }
        eprintln!("Prepare protocol {version}: explicit empty and other group");
        let mut empty = body.clone();
        empty["nodes"] = json!([]);
        let empty = runtime(&service, FIRST, version, &empty).await;
        assert_eq!(empty["ok"], true, "{empty}");
        assert_eq!(empty["result"]["units"], json!([]));
        let other = runtime(&service, OTHER, version, &body).await;
        assert_eq!(other["ok"], true, "{other}");
        assert_eq!(other["result"]["units"], json!([]));
    }
    eprintln!("Prepare protocol {version}: canonical source usage");
    let query: mash_protocol::analytics::Query = serde_json::from_value(json!({
        "sql":"SELECT operation,caller,client FROM usage WHERE call_id='prepare-fixture' ORDER BY id"
    })).unwrap();
    let mut recorded = false;
    for _ in 0..100 {
        let result: mash_protocol::analytics::ResultSet =
            service.json("analytics/query", FIRST, &query).await;
        if !result.rows.is_empty() {
            for row in result.rows {
                assert_eq!(
                    serde_json::to_value(row).unwrap(),
                    json!(["analytics_source", "mcp", "codex"])
                );
            }
            recorded = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(
        recorded,
        "canonical Prepare reads preserve Asking caller metadata"
    );
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_insights_prepare_refuses_forged_claims_and_unavailable_selectors() {
    let service = Service::start();
    ingestion::seed(&service).await;
    let canonical = source(&service, PROTOCOL, None).await;
    let _: Dataset = serde_json::from_value(canonical.clone()).unwrap();
    for (field, value, code) in [
        (
            "content",
            "uploaded text must never execute",
            "invalid_dataset",
        ),
        ("id", "forged-message", "invalid_dataset"),
    ] {
        let mut body = request();
        body["dataset"] = canonical.clone();
        body["dataset"]["messages"][0][field] = value.into();
        let refused = runtime(&service, FIRST, PROTOCOL, &body).await;
        assert_eq!(refused["error"]["code"], code, "{refused}");
    }
    let mut stale = request();
    stale["dataset"] = canonical.clone();
    stale["dataset"]["source_revision"] = "stale".into();
    let refused = runtime(&service, FIRST, PROTOCOL, &stale).await;
    assert_eq!(refused["error"]["code"], "source_changed");
    stale["dataset"] = canonical;
    stale["nodes"] = json!([]);
    let ambiguous = runtime(&service, FIRST, PROTOCOL, &stale).await;
    assert_eq!(ambiguous["error"]["code"], "invalid_request");
    for selector in [
        json!({"nodes":["not-in-group"]}),
        json!({"agents":["not-a-provider"]}),
    ] {
        let mut body = request();
        if selector.get("nodes").is_some() {
            body["nodes"] = selector["nodes"].clone();
        } else {
            body["request"]["selection"] = selector;
        }
        let refused = runtime(&service, FIRST, PROTOCOL, &body).await;
        assert_eq!(refused["error"]["code"], "unknown_selection", "{refused}");
    }
    assert_eq!(
        service
            .post("analytics/runtime", "invalid-token", &request())
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    service.cleanup().await;
}
