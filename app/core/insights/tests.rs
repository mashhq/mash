use super::*;

#[test]
fn analytics_reports_are_namespaced_by_full_database_filename() {
    let first = std::path::Path::new("history/first.sqlite3");
    let second = std::path::Path::new("history/first.db");
    assert_eq!(
        reports::directory(first),
        std::path::Path::new("history/first.sqlite3.insights-reports")
    );
    assert_ne!(reports::directory(first), reports::directory(second));
}

#[test]
fn analytics_query_rejects_invalid_limits_and_hides_transport_scope() {
    let mut query: Query = serde_json::from_str(r#"{"sql":"SELECT 1","scope":"shared"}"#).unwrap();
    assert!(validate(&query).is_ok());
    assert_eq!(query.scope, Scope::Shared);
    let encoded = serde_json::to_value(&query).unwrap();
    assert!(encoded.get("scope").is_none());
    query.limits.max_rows = 0;
    assert!(validate(&query).is_err());
    assert!(
        validate_schema(Schema {
            format_version: 2,
            tables: Vec::new()
        })
        .is_err()
    );
}

#[tokio::test]
async fn analytics_unavailable_runtime_is_explicit() {
    let directory = tempfile::tempdir().unwrap();
    let result = runtime::invoke::<Schema>(
        &directory.path().join("missing"),
        directory.path(),
        types::ProcessRequest::Schema,
        1,
    )
    .await
    .unwrap_err();
    assert!(result.error.message.contains("optional Mash Insights"));
}

#[cfg(unix)]
#[tokio::test]
async fn analytics_runtime_validates_process_success_marker() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("engine");
    for (marker, valid) in [("true", true), ("false", false)] {
        let script = format!(
            "#!/bin/sh\ncat >/dev/null\nprintf '%s' '{{\"ok\":{marker},\"result\":{{\"format_version\":1,\"tables\":[]}}}}'\n"
        );
        std::fs::write(&executable, script).unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let result = runtime::invoke::<Schema>(
            &executable,
            directory.path(),
            types::ProcessRequest::Schema,
            1000,
        )
        .await;
        assert_eq!(result.is_ok(), valid);
    }
}

#[tokio::test]
async fn analytics_source_changes_are_rejected_after_work() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("silver.sqlite3");
    let storage = crate::storage::Storage::open(&path).unwrap();
    let config = directory.path().join("node.toml");
    std::fs::write(&config, "version = 1\n[providers]\n").unwrap();
    let configuration = crate::config::load(Some(&config)).unwrap();
    let before = source(&configuration, &path, Scope::Local).await.unwrap();
    storage
        .connection
        .execute(
            "INSERT INTO chats(id,provider,title) VALUES('new','codex','New chat')",
            [],
        )
        .unwrap();
    assert!(
        current(&configuration, &path, Scope::Local, &before.snapshot_id)
            .await
            .is_err()
    );
}
