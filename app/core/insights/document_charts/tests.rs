use super::{Plan, analysis, documents::ReportSectionKind, plan, reports};
use crate::core::insights::document_sections_tests::prepared;
use serde_json::json;

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "One scoped service fixture checks saved, activity, hourly and stored topic reads against unchanged and changing revisions."
)]
async fn chart_execution_keeps_scope_at_service_boundary_and_rejects_changed_history() {
    use axum::{
        Json, Router,
        extract::{OriginalUri, State},
        routing::post,
    };
    use serde_json::Value;
    use std::sync::{Arc, Mutex};
    type Seen = Arc<Mutex<Vec<(String, Value)>>>;
    async fn answer(
        State((seen, change)): State<(Seen, bool)>,
        OriginalUri(uri): OriginalUri,
        Json(request): Json<Value>,
    ) -> Json<Value> {
        let mut seen = seen.lock().unwrap();
        if uri.path().ends_with("/topics") {
            let selection = request["selection"].clone();
            seen.push((uri.path().into(), request));
            return Json(json!({
                "kind":"stored_topics", "format_version":1, "source_revision":"snapshot",
                "scope":selection, "generation":0, "recipe":null, "freshness":"missing",
                "embeddings":{"state":"installed"},
                "methods":{"grouping":null,"preparation":null,"keywords":null,"embedding":null},
                "sources":[], "topics":[], "members":[], "warnings":[],
                "coverage":{"selected_turns":0,"processed_turns":0,"classified_turns":0,"outlier_turns":0}
            }));
        }
        seen.push((uri.path().into(), request));
        if uri.path().ends_with("/revision") {
            let reads = seen
                .iter()
                .filter(|(path, _)| path.ends_with("/revision"))
                .count();
            return Json(
                json!({"source_revision":if change && reads > 1 {"changed"} else {"snapshot"},"sources":[]}),
            );
        }
        Json(
            json!({"columns":[],"rows":[],"truncated":false,"warnings":[],"provenance":{
                "source_revision":"snapshot","sources":[],"sql":"SELECT count(*) FROM messages","parameters":{},"executed_at":"now","scope":null,"excluded_undated_messages":0
            }}),
        )
    }
    for (changed, builtin, hourly) in [
        (false, None, false),
        (true, None, false),
        (false, Some(ReportSectionKind::Activity), false),
        (true, Some(ReportSectionKind::Activity), false),
        (false, Some(ReportSectionKind::Activity), true),
        (true, Some(ReportSectionKind::Activity), true),
        (false, Some(ReportSectionKind::ChatMap), false),
        (true, Some(ReportSectionKind::ChatMap), false),
    ] {
        let seen = Seen::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("node.toml");
        std::fs::write(&path, format!("version=1\nproviders={{}}\n[server]\napi_url='http://{address}'\ngroup_id='personal'\nnode_id='desktop'\ntoken_env='MASH_TEST_API_TOKEN'\n")).unwrap();
        let configuration = crate::config::load(Some(&path)).unwrap();
        let app = Router::new()
            .route("/v1/analytics/revision", post(answer))
            .route("/v1/analytics/query", post(answer))
            .route("/v1/analytics/topics", post(answer))
            .with_state((seen.clone(), changed));
        let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let mut prepared = prepared();
        let map = builtin == Some(ReportSectionKind::ChatMap);
        let section = if let Some(kind) = builtin {
            super::documents::ReportSection::Builtin {
                id: "chart".into(),
                kind,
                enabled: true,
                width: super::documents::ReportSectionWidth::Normal,
            }
        } else {
            super::documents::ReportSection::Chart {
                id: "chart".into(),
                chart_id: "c".repeat(32),
                chart_revision: 1,
                definition: Box::new(chart()),
                enabled: true,
                width: super::documents::ReportSectionWidth::Normal,
            }
        };
        prepared.report.definition.sections.push(section);
        let result = super::run(
            &configuration,
            directory.path(),
            super::Request {
                prepared,
                section_id: "chart".into(),
                expected_source_revision: "snapshot".into(),
                hour: hourly.then_some(super::ActivityHour {
                    weekday: 2,
                    hour: 16,
                }),
            },
        )
        .await;
        task.abort();
        // The chat map's stored-topics read is removed, so its sections
        // refuse before any service call, changed or not.
        assert_eq!(result.is_err(), changed || map, "{result:?}");
        if map {
            return;
        }
        let seen = seen.lock().unwrap();
        let endpoint = "/query";
        let (_, query) = seen
            .iter()
            .find(|(path, _)| path.ends_with(endpoint))
            .unwrap();
        assert_eq!(query["nodes"], json!(["daikon"]));
        assert_eq!(query["selection"]["projects"], json!(["mash"]));
        assert_eq!(query["selection"]["exporters"], json!(["hermes-engineer"]));
        assert_eq!(query["selection"]["sources"], json!(["source-a"]));
        assert_eq!(query["selection"]["start"], 1_793_505_600_000_i64);
        assert_eq!(query["selection"]["end"], 1_796_101_200_000_i64);
        assert_eq!(
            seen.iter()
                .filter(|(path, _)| path.ends_with("/revision"))
                .count(),
            2
        );
    }
}

fn chart() -> reports::Definition {
    serde_json::from_value(json!({"name":"Messages","collection":"","sql":"SELECT count(*) FROM messages", "time_zone":"UTC", "show_legend":true,"refresh":"manual"})).unwrap()
}

#[test]
fn report_chart_scope_intersects_filters_and_uses_one_calendar_period() {
    let prepared = prepared();
    let mut chart = chart();
    chart.nodes = Some(vec!["daikon".into(), "elsewhere".into()]);
    chart.selection = Some(
        serde_json::from_value(json!({
        "projects":["mash","other"], "agents":["codex","claude-code"],
            "exporters":["hermes-engineer","other"], "sources":["source-a","other"],
            "chats":[{"source_id":"source-a","chat_id":"chat-a"}],
            "start":1,"end":2
        }))
        .unwrap(),
    );
    chart.period = Some(reports::Period::Rolling { days: 1 });
    chart
        .parameters
        .insert("time_zone".into(), super::Scalar::Text("UTC".into()));
    let Plan::Sql(query) = plan(&prepared, &chart).unwrap() else {
        panic!("expected SQL")
    };
    assert_eq!(query.nodes, Some(vec!["daikon".into()]));
    let scope = query.selection.unwrap();
    let report_scope = prepared
        .report
        .definition
        .scope
        .query_scope(&prepared.period)
        .unwrap();
    assert_eq!(scope.start, report_scope.start);
    assert_eq!(scope.end, report_scope.end);
    assert_eq!(scope.projects, report_scope.projects);
    assert_eq!(scope.agents, report_scope.agents);
    assert_eq!(scope.exporters, report_scope.exporters);
    assert_eq!(scope.sources, report_scope.sources);
    assert!(scope.exclude_subagents);
    assert_eq!(scope.chats.unwrap()[0].chat_id, "chat-a");
    assert_eq!(
        serde_json::to_value(query.parameters).unwrap(),
        json!({
            "from":prepared.period.start,"to":prepared.period.end,"time_zone":prepared.period.time_zone
        })
    );
    assert!(matches!(
        chart.period,
        Some(reports::Period::Rolling { days: 1 })
    ));
}

#[test]
fn unrelated_or_empty_chart_filters_never_become_all_history() {
    for nodes in [vec!["other".into()], vec![]] {
        let mut chart = chart();
        chart.nodes = Some(nodes);
        assert!(plan(&prepared(), &chart).is_err());
    }
    let mut chart = chart();
    chart.selection = Some(serde_json::from_value(json!({"projects":["other"]})).unwrap());
    assert!(plan(&prepared(), &chart).is_err());
}

#[test]
fn unparameterized_chart_keeps_sql_and_does_not_gain_unused_parameters() {
    let chart = chart();
    let Plan::Sql(query) = plan(&prepared(), &chart).unwrap() else {
        panic!("expected SQL")
    };
    assert_eq!(query.sql, chart.sql.unwrap());
    assert!(query.parameters.is_empty());
    assert_eq!(query.selection.unwrap().projects, Some(vec!["mash".into()]));
}

#[test]
fn numerical_chart_inherits_report_scope_zone_and_preserves_chat_selection() {
    let mut chart = chart();
    chart.sql = None;
    let mut options = analysis::Options::reflection();
    options.action = analysis::Action::Topics;
    options.selection.chats = Some(vec![analysis::ChatRef {
        source_id: "source-a".into(),
        chat_id: "a".into(),
    }]);
    options.selection.projects = Some(vec!["other".into(), "mash".into()]);
    options.selection.start = Some("2020-01-01T00:00:00Z".into());
    chart.analysis = Some(options);
    let prepared = prepared();
    let Plan::Analysis(query) = plan(&prepared, &chart).unwrap() else {
        panic!("expected analysis")
    };
    assert_eq!(query.request.time_zone, Some(prepared.period.time_zone));
    assert_eq!(query.request.selection.start, Some(prepared.period.start));
    assert_eq!(query.request.selection.end, Some(prepared.period.end));
    assert_eq!(query.nodes, Some(vec!["daikon".into()]));
    assert_eq!(query.request.selection.projects, Some(vec!["mash".into()]));
    assert_eq!(query.request.selection.chats.unwrap()[0].chat_id, "a");
    assert!(query.request.selection.exclude_subagents);
}
