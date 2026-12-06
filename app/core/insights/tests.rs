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
fn analytics_sql_reports_and_service_results_preserve_visualization() {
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
        "provenance":{"source_revision":"revision","sources":[],"sql":"SELECT 1",
        "parameters":{},"executed_at":"2026-01-02T03:04:05Z",
        "scope":null,"excluded_undated_messages":0}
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
fn analytics_reports_are_namespaced_by_full_configuration_path_and_service() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    let path = root_path.join("node.toml");
    std::fs::write(&path, "version=1\nproviders={}\n[server]\napi_url=\"http://127.0.0.1:8787\"\ngroup_id=\"personal\"\nnode_id=\"desktop\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n").unwrap();
    let mut configuration = crate::config::load(Some(&path)).unwrap();
    let first = reports::directory(&configuration);
    assert_eq!(
        first.parent().unwrap(),
        root_path.join("node.toml.insights-reports")
    );
    configuration.path = root_path.join("node.config");
    assert_ne!(first, reports::directory(&configuration));
    configuration.path = path;
    configuration.shared.as_mut().unwrap().group_id = "work".into();
    assert_ne!(first, reports::directory(&configuration));
    configuration.shared.as_mut().unwrap().group_id = "personal".into();
    configuration.shared.as_mut().unwrap().api_url = "http://127.0.0.1:8788".into();
    assert_ne!(first, reports::directory(&configuration));
}

#[test]
fn analytics_query_preserves_machine_selection_and_rejects_invalid_limits() {
    let mut query: Query =
        serde_json::from_str(r#"{"sql":"SELECT 1","nodes":["desktop"]}"#).unwrap();
    assert!(validate(&query).is_ok());
    assert_eq!(
        query.nodes.as_deref(),
        Some(["desktop".to_owned()].as_slice())
    );
    let encoded = serde_json::to_value(&query).unwrap();
    assert_eq!(encoded["nodes"], serde_json::json!(["desktop"]));
    assert!(serde_json::from_str::<Query>(r#"{"sql":"SELECT 1","scope":"shared"}"#).is_err());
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

/// A configuration whose runtime is the local `executable`.
pub(super) fn local_runtime(
    directory: &std::path::Path,
    executable: &std::path::Path,
) -> crate::config::ResolvedConfig {
    let path = directory.join("node.toml");
    std::fs::write(
        &path,
        format!(
            "version=1\nproviders={{}}\n[analytics]\nexecutable='{}'\n",
            executable.display()
        ),
    )
    .unwrap();
    crate::config::load(Some(&path)).unwrap()
}

#[tokio::test]
async fn analytics_unavailable_runtime_is_explicit() {
    let directory = tempfile::tempdir().unwrap();
    let result = runtime::invoke::<Schema>(
        &local_runtime(directory.path(), &directory.path().join("missing")),
        types::ProcessRequest::ReportInspect {
            request: reports::Action::List,
        },
        1,
    )
    .await
    .unwrap_err();
    assert!(result.error.message.contains("[analytics].executable"));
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
            &local_runtime(directory.path(), &executable),
            types::ProcessRequest::ReportInspect {
                request: reports::Action::List,
            },
            1000,
        )
        .await;
        assert_eq!(result.is_ok(), valid);
    }
}
