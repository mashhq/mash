use super::*;

#[test]
fn analytics_distribution_chart_contract_and_invalid_options() {
    for chart in [
        serde_json::json!({"type":"pie","x":"agent","y":"messages"}),
        serde_json::json!({"type":"donut","x":"agent","y":"messages"}),
        serde_json::json!({"type":"bar","x":"seconds","y":"tool", "orientation":"horizontal", "tooltip":["calls"], "x_title":"Duration in seconds"}),
        serde_json::json!({"type":"histogram","x":"minutes","bins":[0.0,5.0,15.0,60.0],"overflow":true,"normalize":"within_color"}),
    ] {
        let query: Query =
            serde_json::from_value(serde_json::json!({"sql":"SELECT 1","chart":chart})).unwrap();
        assert!(validate(&query).is_ok());
        let encoded = serde_json::to_value(query).unwrap();
        for (key, value) in chart.as_object().unwrap() {
            assert_eq!(&encoded["chart"][key], value);
        }
    }
    for chart in [
        serde_json::json!({"type":"histogram","x":"n"}),
        serde_json::json!({"type":"histogram","x":"n","bins":[1,1]}),
        serde_json::json!({"type":"histogram","x":"n","bins":[2,1]}),
        serde_json::json!({"type":"histogram","x":"n","bins":[0,1],"y":"n"}),
        serde_json::json!({"type":"histogram","x":"n","bins":[0,1],"tooltip":[]}),
        serde_json::json!({"type":"pie","x":"agent"}),
        serde_json::json!({"type":"bar","x":"agent","y":"n","bins":[0,1]}),
        serde_json::json!({"type":"line","x":"agent","y":"n","orientation":"horizontal"}),
    ] {
        let query: Query =
            serde_json::from_value(serde_json::json!({"sql":"SELECT 1","chart":chart})).unwrap();
        assert!(validate(&query).is_err());
    }
}

#[test]
fn analytics_topic_terms_preserve_old_results_and_measured_weights() {
    let old = serde_json::json!({
        "id": "theme-1", "label": "Testing", "label_method": "keywords",
        "keywords": ["testing"], "weighted_units": 2.5, "representative_units": []
    });
    let topic: analysis::Topic = serde_json::from_value(old.clone()).unwrap();
    assert!(topic.terms.is_empty());
    assert!(matches!(topic.term_basis, analysis::TermBasis::Model));

    let mut measured = old;
    measured["terms"] = serde_json::json!([
        {"term": "testing", "weight": 0.125},
        {"term": "café", "weight": 0.0625}
    ]);
    let topic: analysis::Topic = serde_json::from_value(measured.clone()).unwrap();
    measured["signature"] = serde_json::Value::Null;
    measured["qualification"] = serde_json::Value::Null;
    measured["matched_units"] = serde_json::Value::Null;
    measured["term_basis"] = serde_json::json!("model");
    assert_eq!(serde_json::to_value(topic).unwrap(), measured);
    for terms in [
        serde_json::json!([{"term": "", "weight": 0.1}]),
        serde_json::json!([{"term": "testing", "weight": 0.0}]),
        serde_json::json!([{"term": "testing", "weight": -0.1}]),
        serde_json::json!([{"term": "testing", "weight": 1.1}]),
        serde_json::json!([{"term": "testing", "weight": null}]),
        serde_json::json!([{"term": "testing", "weight": "0.1"}]),
        serde_json::json!([{"term": "testing", "weight": true}]),
        serde_json::json!([{"term": 1, "weight": 0.1}]),
        serde_json::json!(vec![
            serde_json::json!({"term": "testing", "weight": 0.01});
            26
        ]),
    ] {
        measured["terms"] = terms;
        assert!(serde_json::from_value::<analysis::Topic>(measured.clone()).is_err());
    }
    measured["terms"] = serde_json::json!([{"term": "testing", "weight": 1}]);
    let topic: analysis::Topic = serde_json::from_value(measured).unwrap();
    assert_eq!(topic.terms[0].weight, 1.0);
}

#[test]
fn analytics_analysis_selection_preserves_instants_and_rejects_invalid_limits() {
    let mut options: analysis::Options = serde_json::from_str(
        r#"{
        "action":"topics","selection":{"start":"2026-01-02T03:04:05.123+01:00"}
    }"#,
    )
    .unwrap();
    assert!(analysis::validate(&options).is_ok());
    let selected = analysis::selection(&options).unwrap();
    assert_eq!(selected.start, Some(1_767_319_445_123));
    options.selection.start = Some("2026-01-02T03:04:05".into());
    assert!(analysis::validate(&options).is_err());
    options.selection.start = None;
    options.limits.timeout_ms = 0;
    assert!(analysis::validate(&options).is_err());
}

#[test]
fn analytics_existing_sql_reports_and_results_remain_readable() {
    let definition: reports::Definition = serde_json::from_str(
        r#"{
        "name":"Messages","collection":"My reports","sql":"SELECT 1",
        "time_zone":"UTC","show_legend":true,"refresh":"manual"
    }"#,
    )
    .unwrap();
    assert!(definition.analysis.is_none());
    assert_eq!(definition.sql.as_deref(), Some("SELECT 1"));
    let result: ResultSet = serde_json::from_str(
        r#"{
        "columns":[],"rows":[],"truncated":false,"warnings":[],
        "provenance":{"source_revision":"snapshot","sources":[],"sql":"SELECT 1",
        "parameters":{},"executed_at":"2026-01-02T03:04:05Z"}
    }"#,
    )
    .unwrap();
    assert!(matches!(result.provenance, Provenance::Query(_)));
    assert!(result.vega_lite.is_none());
    assert!(result.vega.is_none());
    let mut encoded = serde_json::to_value(result).unwrap();
    encoded["visualization"] = serde_json::json!({
        "type": "wordcloud", "x": "term", "y": "weight",
        "color": "topic_id", "color_domain": ["theme-1"], "title": null
    });
    encoded["vega"] = serde_json::json!({
        "$schema": "https://vega.github.io/schema/vega/v5.json",
        "data": [{"name": "terms", "values": [{"term": "testing", "weight": 0.125}]}],
        "marks": []
    });
    let wordcloud: ResultSet = serde_json::from_value(encoded.clone()).unwrap();
    assert!(matches!(
        wordcloud.visualization.as_ref().unwrap().kind,
        ChartKind::Wordcloud
    ));
    assert_eq!(serde_json::to_value(wordcloud).unwrap(), encoded);
}

#[tokio::test]
async fn analytics_embeddings_missing_assets_do_not_install() {
    let directory = tempfile::tempdir().unwrap();
    let models = directory.path().join("models");
    let result = embeddings::embed(
        &models,
        false,
        embeddings::Input {
            texts: vec![embeddings::Text {
                fingerprint: "source/unit".into(),
                content: "hello world".into(),
            }],
            device: embeddings::Device::Cpu,
            accelerated: None,
        },
    )
    .await;
    assert!(result.is_err());
    assert!(!models.join("installed.json").exists());
}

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
        current(&configuration, &path, Scope::Local, &before.source_revision)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn analytics_planned_source_checks_freshness_without_loading_messages() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("silver.sqlite3");
    let storage = crate::storage::Storage::open(&path).unwrap();
    let config = directory.path().join("node.toml");
    std::fs::write(&config, "version = 1\n[providers]\n").unwrap();
    let configuration = crate::config::load(Some(&config)).unwrap();
    storage.connection.execute_batch("INSERT INTO chats(id,provider,title) VALUES('chat','codex','New chat');
        INSERT INTO messages(id,chat_id,ordinal,role,content_packed) VALUES('message','chat',0,'user','hello');").unwrap();
    let plan = crate::analytics::ReadPlan {
        tables: [crate::analytics::Table::Chats].into(),
        selection: None,
    };
    let before = source_planned(&configuration, &path, Scope::Local, plan.clone())
        .await
        .unwrap();
    assert_eq!(before.chats.len(), 1);
    assert!(before.messages.is_empty());
    current_planned(
        &configuration,
        &path,
        Scope::Local,
        plan.clone(),
        &before.source_revision,
    )
    .await
    .unwrap();
    storage
        .connection
        .execute("UPDATE chats SET title='Changed' WHERE id='chat'", [])
        .unwrap();
    let error = current_planned(
        &configuration,
        &path,
        Scope::Local,
        plan,
        &before.source_revision,
    )
    .await
    .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::SourceChanged);
}
