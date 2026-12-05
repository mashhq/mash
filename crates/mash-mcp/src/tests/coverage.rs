use super::*;

fn freshness() -> crate::shared::Freshness {
    serde_json::from_value(json!({
        "group_id":"group", "nodes":[{"node_id":"machine", "instance":"instance", "revision":1,
            "last_synced_at":null,"last_updated_at":null,"chats":2,"messages":20}]
    }))
    .unwrap()
}

#[tokio::test]
async fn scoped_status_preserves_unknown_counts_without_proving_absence() {
    let root = tempfile::tempdir().unwrap();
    let router = axum::Router::new().route(
        "/v1/freshness",
        axum::routing::get(|| async { axum::Json(freshness()) }),
    );
    let fixture = super::service::Fixture::start(root.path(), router, "").await;
    for (after, before) in [(0, 2), (2, 3)] {
        let response = fixture
            .mash
            .status(Parameters(
                serde_json::from_value(json!({
                    "coverage":{"provider":["codex"],"after":after,"before":before}
                }))
                .unwrap(),
            ))
            .await;
        assert_ne!(response.is_error, Some(true), "{response:?}");
        let readable = &response.content[0].as_text().unwrap().text;
        assert!(readable.contains("Absence proven: false"));
        assert!(readable.contains("historical-scan-scope-unrecorded"));
        assert!(readable.contains("Provider scan coverage: unknown/unreported"));
        let data = response.structured_content.unwrap();
        assert_eq!(data["coverage"]["absence_proven"], false);
        let member = &data["coverage"]["members"][0];
        assert!(member["retained"].is_null());
        assert!(member["providers"].is_null());
    }
    let unknown = fixture
        .mash
        .status(Parameters(
            serde_json::from_value(json!({
                "coverage":{"provider":["claude-code"]}
            }))
            .unwrap(),
        ))
        .await
        .structured_content
        .unwrap();
    assert!(unknown["coverage"]["members"][0]["providers"].is_null());
    let unavailable = fixture
        .mash
        .status(Parameters(
            serde_json::from_value(json!({
                "coverage":{"node":["missing-machine"]}
            }))
            .unwrap(),
        ))
        .await
        .structured_content
        .unwrap();
    assert_eq!(
        unavailable["coverage"]["unavailable_nodes"],
        json!(["missing-machine"])
    );
    assert_eq!(unavailable["coverage"]["members"], json!([]));
    let invalid = fixture
        .mash
        .status(Parameters(
            serde_json::from_value(json!({
                "coverage":{"after":3,"before":2}
            }))
            .unwrap(),
        ))
        .await;
    assert_eq!(invalid.is_error, Some(true));
}

#[test]
fn service_aggregate_certificates_do_not_become_scoped_coverage() {
    for scoped in [false, true] {
        let scope = crate::core::coverage::Scope {
            provider: if scoped {
                vec![Provider::Codex]
            } else {
                vec![]
            },
            ..Default::default()
        };
        let value = serde_json::to_value(
            mash_app::core::coverage::server_members(&freshness(), &scope).unwrap(),
        )
        .unwrap();
        assert!(value[0]["providers"].is_null());
        if scoped {
            assert!(value[0]["retained"].is_null());
        } else {
            assert_eq!(value[0]["retained"]["messages"], 20);
        }
    }
}

#[tokio::test]
async fn unavailable_service_cannot_report_scoped_coverage() {
    let root = tempfile::tempdir().unwrap();
    let router = axum::Router::new().route(
        "/v1/freshness",
        axum::routing::get(|| async { axum::http::StatusCode::SERVICE_UNAVAILABLE }),
    );
    let fixture = super::service::Fixture::start(root.path(), router, "").await;
    let result = fixture
        .mash
        .status(Parameters(
            serde_json::from_value(json!({
                "coverage":{"provider":["codex"]}
            }))
            .unwrap(),
        ))
        .await;
    assert_eq!(result.is_error, Some(true), "{result:?}");
    let value = result.structured_content.unwrap();
    assert!(value.get("coverage").is_none());
    assert!(value["error"]["message"].is_string());
    let status = fixture
        .mash
        .status(Parameters(serde_json::from_value(json!({})).unwrap()))
        .await;
    assert_ne!(status.is_error, Some(true), "{status:?}");
    let value = status.structured_content.unwrap();
    assert_eq!(value["ready"], false);
    assert_eq!(value["server"]["state"], "unavailable");
    assert!(value["history"].is_null());
}
