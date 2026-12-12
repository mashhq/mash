use super::{Chart, analysis, reports};
use serde_json::{Value, json};

fn result() -> Value {
    let provenance = json!({
        "operation":"topics", "source_revision":"snapshot", "sources":[],
        "executed_at":"2026-12-05T00:00:00Z", "run_id":"run",
        "request":{"action":"topics"}, "input_fingerprint":"input",
        "algorithm":"nmf", "software":{}, "recipe":"recipe", "device":"cpu",
        "precision":"float64"
    });
    let provenance: analysis::Provenance = serde_json::from_value(provenance).unwrap();
    let provenance = serde_json::to_value(provenance).unwrap();
    let coverage: analysis::Coverage = serde_json::from_value(json!({
        "selected_units":1, "empty_units":0, "eligible_units":1,
        "sampled_out_units":0, "attempted_units":1, "unusable_units":0,
        "analysed_units":1, "unknown_time_messages":0, "selected_messages":1,
        "text_bytes":20, "sampled":false
    }))
    .unwrap();
    let coverage = serde_json::to_value(coverage).unwrap();
    json!({
        "kind":"topics", "format_version":1, "run_id":"run", "unit":"chat", "text":"user",
        "topics":[{"id":"topic", "label":"Testing", "label_method":"keywords",
            "keywords":["test"], "representative_units":[]}],
        "units":[{"ref":{"source_id":"local", "chat_id":"chat"},
            "title":"Test coverage", "timestamps":[1_796_428_800_000_i64]}],
        "topic_weights":{"topic":[1.0]}, "warnings":[], "charts":{},
        "coverage":coverage, "provenance":provenance,
        "phases":{
            "kind":"project_timeline", "format_version":1, "run_id":"run",
            "interval":"day", "min_share":0.15, "min_units":1,
            "phases":[{"id":"phase", "topic_id":"topic", "signature":"signature",
                "label":"Testing", "topic_label":"Testing", "start":"2026-12-05", "end":"2026-12-06",
                "unit_indices":[0], "activity":[{"period":"2026-12-05",
                    "end":"2026-12-06", "unit_count":1, "support":1.0, "share":1.0}]}],
            "activity":[{"period":"2026-12-05", "end":"2026-12-06",
                "unit_count":1,"chat_count":1}],
            "markers":[], "gaps":[], "warnings":[], "provenance":provenance,
            "analysis_coverage":coverage,
            "coverage":{"analysed_units":1, "dated_units":1, "undated_units":0,
                "unknown_time_messages":0, "start":"2026-12-05", "end":"2026-12-06",
                "sampled":false}
        }
    })
}

#[test]
fn analytics_project_timeline_preserves_evidence_and_historical_reports() {
    let wire = result();
    let parsed: analysis::Result = serde_json::from_value(wire.clone()).unwrap();
    parsed.validate_timeline().unwrap();
    let encoded = serde_json::to_value(parsed).unwrap();
    assert_eq!(encoded["phases"], wire["phases"]);
    let restored: reports::ReportResult = serde_json::from_value(encoded).unwrap();
    let reports::ReportResult::Analysis(restored) = restored else {
        panic!("expected a restored analytical report");
    };
    restored.validate_timeline().unwrap();
    let mut legacy = wire;
    legacy.as_object_mut().unwrap().remove("phases");
    let parsed: analysis::Result = serde_json::from_value(legacy).unwrap();
    parsed.validate_timeline().unwrap();
    assert!(
        serde_json::to_value(parsed)
            .unwrap()
            .get("phases")
            .is_none()
    );
}

#[test]
fn analytics_project_timeline_rejects_invalid_evidence_dates_and_counts() {
    for (pointer, value) in [
        ("/phases/phases/0/unit_indices/0", json!(1)),
        ("/phases/phases/0/unit_indices", json!([])),
        ("/phases/phases/0/topic_id", json!("missing")),
        ("/phases/phases/0/end", json!("2026-12-05")),
        ("/phases/phases/0/start", json!("not-a-date")),
        ("/phases/phases/0/activity/0/share", json!(1.1)),
        ("/phases/phases/0/activity/0/support", json!(-1)),
        ("/phases/phases/0/activity/0/period", json!("2026-12-04")),
        ("/phases/phases/0/activity/0/end", json!("2026-12-07")),
        ("/phases/phases/0/start", json!("2026-12-04")),
        ("/phases/phases/0/end", json!("2026-12-07")),
        ("/phases/coverage/dated_units", json!(2)),
        ("/phases/coverage/end", json!("2026-12-07")),
        ("/phases/analysis_coverage/selected_units", json!(2)),
        ("/phases/activity/0/chat_count", json!(2)),
        ("/phases/provenance/source_revision", json!("stale")),
        ("/phases/provenance/run_id", json!("stale")),
        ("/phases/format_version", json!(2)),
    ] {
        let mut wire = result();
        *wire.pointer_mut(pointer).unwrap() = value;
        let parsed: analysis::Result = serde_json::from_value(wire).unwrap();
        assert!(parsed.validate_timeline().is_err(), "accepted {pointer}");
    }
}

#[test]
fn analytics_project_timeline_rejects_duplicate_evidence_and_overlapping_gaps() {
    let mut duplicates = result();
    let mut second = duplicates["units"][0].clone();
    second["ref"]["chat_id"] = json!("second-chat");
    duplicates["units"].as_array_mut().unwrap().push(second);
    for pointer in [
        "/coverage/analysed_units",
        "/phases/analysis_coverage/analysed_units",
        "/phases/coverage/analysed_units",
        "/phases/coverage/dated_units",
    ] {
        *duplicates.pointer_mut(pointer).unwrap() = json!(2);
    }
    duplicates["phases"]["phases"][0]["unit_indices"] = json!([0, 0]);
    let parsed: analysis::Result = serde_json::from_value(duplicates).unwrap();
    assert!(parsed.validate_timeline().is_err());

    for (field, value) in [
        (
            "gaps",
            json!([{
                "start":"2026-12-05", "end":"2026-12-06", "label":"No analysed conversations"
            }]),
        ),
        (
            "activity",
            json!([
                {"period":"2026-12-05", "end":"2026-12-06", "unit_count":1, "chat_count":1},
                {"period":"2026-12-05", "end":"2026-12-06", "unit_count":1, "chat_count":1}
            ]),
        ),
    ] {
        let mut wire = result();
        wire["phases"][field] = value;
        let parsed: analysis::Result = serde_json::from_value(wire).unwrap();
        assert!(
            parsed.validate_timeline().is_err(),
            "accepted invalid {field}"
        );
    }
    let mut wire = result();
    wire["phases"]["provenance"]["sources"] = json!([{
        "id":"unexpected", "node":"local", "revision":1, "record_revision":"1",
        "schema_version":70, "coverage":"complete"
    }]);
    let parsed: analysis::Result = serde_json::from_value(wire).unwrap();
    assert!(parsed.validate_timeline().is_err());
}

#[test]
fn analytics_project_timeline_accepts_empty_periods_between_observed_activity() {
    let mut wire = result();
    wire["phases"]["coverage"]["end"] = json!("2026-12-08");
    wire["phases"]["activity"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "period":"2026-12-07", "end":"2026-12-08", "unit_count":1, "chat_count":1
        }));
    wire["phases"]["gaps"] = json!([{
        "start":"2026-12-06", "end":"2026-12-07", "label":"No analysed conversations"
    }]);
    let parsed: analysis::Result = serde_json::from_value(wire).unwrap();
    parsed.validate_timeline().unwrap();
}

#[test]
fn analytics_project_timeline_range_chart_requires_bounded_end_column() {
    for (kind, end, valid) in [
        ("range_bar", Some("end".to_owned()), true),
        ("range_bar", None, false),
        ("range_bar", Some(String::new()), false),
        ("range_bar", Some("a".repeat(257)), false),
        ("bar", Some("end".to_owned()), false),
        ("bar", None, true),
    ] {
        let chart: Chart = serde_json::from_value(json!({
            "type":kind, "x":"start", "y":"label", "x_end":end
        }))
        .unwrap();
        assert_eq!(chart.validate().is_ok(), valid);
        let restored: Chart = serde_json::from_value(serde_json::to_value(chart).unwrap()).unwrap();
        assert_eq!(restored.x_end, end);
    }
}

#[test]
fn analytics_project_timeline_request_is_optional_and_topics_only() {
    let legacy: analysis::Options = serde_json::from_value(json!({"action":"topics"})).unwrap();
    assert!(legacy.timeline.is_none());
    for (action, timeline, valid) in [
        ("topics", json!({}), true),
        ("topics", json!({"min_share":1.1}), false),
        ("topics", json!({"min_units":0}), false),
        ("preview", json!({}), false),
        ("prepare", json!({}), false),
        ("clusters", json!({}), false),
    ] {
        let request: analysis::Options = serde_json::from_value(json!({
            "action":action, "timeline":timeline
        }))
        .unwrap();
        assert_eq!(analysis::validate(&request).is_ok(), valid);
    }
    let request: analysis::Options = serde_json::from_value(json!({
        "action":"topics", "timeline":{}
    }))
    .unwrap();
    assert_eq!(
        serde_json::to_value(request).unwrap()["timeline"],
        json!({
            "interval":"week", "min_share":0.15, "min_units":1
        })
    );
}

#[test]
fn analytics_requests_carry_the_zone_their_days_are_counted_in() {
    for (zone, valid) in [
        (json!("America/New_York"), true),
        (json!("Asia/Kolkata"), true),
        (json!("UTC"), true),
        (json!("Mars/Base"), false),
        (json!(""), false),
    ] {
        for action in ["preview", "topics", "clusters"] {
            let request: analysis::Options = serde_json::from_value(json!({
                "action":action, "time_zone":zone
            }))
            .unwrap();
            assert_eq!(
                analysis::validate(&request).is_ok(),
                valid,
                "{action} {zone}"
            );
        }
    }
    // The runtime is sent the zone with the timeline it bins.
    let request: analysis::Options = serde_json::from_value(json!({
        "action":"topics", "timeline":{"interval":"day"}, "time_zone":"America/New_York"
    }))
    .unwrap();
    let wire = serde_json::to_value(&request).unwrap();
    assert_eq!(wire["time_zone"], "America/New_York");
    assert_eq!(wire["timeline"]["interval"], "day");
    // A request stored before zones, and the runtime's echo of one with an
    // explicit null, keep meaning UTC and are written back unchanged.
    for stored in [
        json!({"action":"topics"}),
        json!({"action":"topics", "time_zone":null}),
    ] {
        let request: analysis::Options = serde_json::from_value(stored).unwrap();
        assert!(analysis::validate(&request).is_ok());
        let written = serde_json::to_value(request).unwrap();
        assert!(!written.as_object().unwrap().contains_key("time_zone"));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn analytics_project_timeline_process_preserves_payload() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("engine");
    let wire = result();
    let output = json!({"ok":true, "result":wire});
    let script = format!("#!/bin/sh\ncat >/dev/null\ncat <<'RESULT'\n{output}\nRESULT\n");
    std::fs::write(&executable, script).unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    let parsed: analysis::Result = super::runtime::invoke(
        &super::tests::local_runtime(directory.path(), &executable),
        super::types::ProcessRequest::ReportInspect {
            request: super::reports::Action::List,
        },
        1000,
    )
    .await
    .unwrap();
    parsed.validate_timeline().unwrap();
    assert_eq!(
        serde_json::to_value(parsed).unwrap()["phases"],
        wire["phases"]
    );
}
