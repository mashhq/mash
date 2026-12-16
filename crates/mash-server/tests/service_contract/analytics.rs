use super::*;
use mash_history::history::analytics::{self, Limits, Query, ResultSet, Scalar};
use std::collections::BTreeMap;

fn query() -> Query {
    Query {
        nodes: None,
        selection: None,
        sql: "SELECT count(*) AS prompts FROM messages WHERE role=$role".into(),
        parameters: BTreeMap::from([("role".into(), Scalar::Text("user".into()))]),
        limits: Limits::default(),
    }
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_analytics_uses_canonical_history_and_enforces_group_scope() {
    let service = Service::start();
    ingestion::seed(&service).await;
    let request = query();
    assert_eq!(
        service
            .post("analytics/query", "invalid-token", &request)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let result: ResultSet = service.json("analytics/query", SECOND, &request).await;
    assert_eq!(result.rows, vec![vec![Scalar::Integer(2)]]);
    assert!(!result.truncated);
    let other: ResultSet = service.json("analytics/query", OTHER, &request).await;
    assert_eq!(other.rows, vec![vec![Scalar::Integer(0)]]);
    let mut scoped = request.clone();
    scoped.nodes = Some(vec!["second".into()]);
    let own: ResultSet = service.json("analytics/query", SECOND, &scoped).await;
    assert_eq!(own.rows, vec![vec![Scalar::Integer(0)]]);
    let revision: analytics::Revision = service
        .json(
            "analytics/revision",
            FIRST,
            &analytics::RevisionQuery { nodes: None },
        )
        .await;
    assert_eq!(revision.source_revision, result.provenance.source_revision);
    let source: analytics::Dataset = service
        .json(
            "analytics/source",
            FIRST,
            &analytics::SourceQuery {
                nodes: None,
                selection: None,
            },
        )
        .await;
    assert_eq!(source.messages.len(), 3);
    assert_eq!(source.source_revision, revision.source_revision);
    scoped.nodes = Some(vec!["not-authorized".into()]);
    assert!(
        service
            .post("analytics/query", FIRST, &scoped)
            .await
            .status()
            .is_client_error()
    );
    for sql in ["DELETE FROM messages", "SELECT * FROM mash.messages"] {
        let mut invalid = request.clone();
        invalid.sql = sql.into();
        invalid.parameters.clear();
        assert!(
            service
                .post("analytics/query", FIRST, &invalid)
                .await
                .status()
                .is_client_error()
        );
    }
    let mut invalid = request;
    invalid.limits.max_rows = 0;
    assert_eq!(
        service
            .post("analytics/query", FIRST, &invalid)
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_typed_counts_preserve_machine_scope_and_reject_sql_fields() {
    let service = Service::start();
    ingestion::seed(&service).await;
    let request = serde_json::json!({
        "node": "first",
        "request": {"target":"messages", "group_by":"provider"}
    });
    let result: serde_json::Value = service.json("query", SECOND, &request).await;
    assert_eq!(result["columns"], serde_json::json!(["group_key", "count"]));
    assert_eq!(
        result["rows"],
        serde_json::json!([{"group_key":"codex", "count":3}])
    );
    assert_eq!(result["truncated"], false);
    let other: serde_json::Value = service.json("query", OTHER, &request).await;
    assert_eq!(other["rows"], serde_json::json!([]));
    let unavailable = serde_json::json!({"node":"second", "request":{"target":"messages"}});
    assert_eq!(
        service.post("query", OTHER, &unavailable).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        service
            .post("query", "invalid-token", &request)
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let invalid = serde_json::json!({
        "node": "first",
        "request": {"target":"messages", "sql":"SELECT 1"}
    });
    assert_eq!(
        service.post("query", FIRST, &invalid).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    service.cleanup().await;
}
