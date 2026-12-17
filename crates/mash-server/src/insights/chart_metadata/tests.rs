use super::Provenance;
use serde_json::{Value, json};

fn query() -> Value {
    json!({"source_revision":"r","sources":[],"sql":"","parameters":{},"executed_at":"descriptive"})
}

fn analysis() -> Value {
    json!({"operation":"topics","source_revision":"r","sources":[],
        "executed_at":"descriptive","run_id":"run","request":{"action":"topics"},
        "input_fingerprint":"fingerprint","algorithm":"nmf","software":{}})
}

fn read(raw: &str) -> Option<Provenance> {
    let value: Provenance = serde_json::from_str(raw).ok()?;
    value.validate().ok()?;
    Some(value)
}

fn valid(value: &Value) -> bool {
    read(&value.to_string()).is_some()
}

fn output(value: &Value) -> Value {
    serde_json::to_value(read(&value.to_string()).unwrap()).unwrap()
}

#[test]
fn insights_chart_metadata_query_defaults_remain_descriptive_and_strict() {
    let mut value = query();
    value["sources"] = json!([{"id":"s","node":"node","revision":u64::MAX,"record_revision":"r","schema_version":-1}]);
    value["scope"] = json!({"agents":["historical-agent"],"start":i64::MAX,"end":u64::MAX});
    value["coverage"] = json!([{"field":"subject","chats":u64::MAX}]);
    let encoded = output(&value);
    assert_eq!(encoded["sql"], "");
    assert_eq!(encoded["executed_at"], "descriptive");
    assert_eq!(encoded["sources"][0]["coverage"], "unknown");
    assert_eq!(encoded["scope"]["agents"], json!(["historical-agent"]));
    assert!(encoded["scope"]["chats"].is_null());
    assert_eq!(encoded["scope"]["exclude_subagents"], false);
    assert_eq!(encoded["coverage"][0]["current"], 0);
    assert_eq!(encoded["excluded_undated_messages"], 0);
    for bad in [
        json!({"start":4,"end":4}),
        json!({"chats":[],"turns":[]}),
        json!({"start":1.0}),
    ] {
        value["scope"] = bad;
        assert!(!valid(&value));
    }
}

#[test]
fn insights_chart_metadata_parameters_and_identity_integers_never_round() {
    for integer in [
        "-9223372036854775808",
        "9223372036854775808",
        "18446744073709551615",
    ] {
        let raw = format!(
            r#"{{"source_revision":"r","sources":[{{"id":"s","node":"n","revision":{integer},"record_revision":"r","schema_version":{integer}}}],"sql":"","parameters":{{"integer":{integer}}},"executed_at":""}}"#
        );
        let encoded = serde_json::to_string(&read(&raw).unwrap()).unwrap();
        assert!(encoded.contains(&format!(r#""integer":{integer}"#)));
        assert!(encoded.contains(&format!(r#""revision":{integer}"#)));
    }
    for integer in [
        "-9223372036854775809",
        "18446744073709551616",
        "99999999999999999999999999999999999999999",
    ] {
        let mut raw = query().to_string();
        raw = raw.replace(
            r#""parameters":{}"#,
            &format!(r#""parameters":{{"n":{integer}}}"#),
        );
        assert!(read(&raw).is_none());
        let mut value = query();
        value["sources"] =
            json!([{"id":"s","node":"n","revision":0,"record_revision":"r","schema_version":0}]);
        let raw = value
            .to_string()
            .replace(r#""revision":0"#, &format!(r#""revision":{integer}"#));
        assert!(read(&raw).is_none());
    }
    for scalar in [
        "1e30",
        "1.25",
        "true",
        "null",
        r#""18446744073709551616.01""#,
    ] {
        let raw = query().to_string().replace(
            r#""parameters":{}"#,
            &format!(r#""parameters":{{"n":{scalar}}}"#),
        );
        assert!(read(&raw).is_some());
    }
    for scalar in ["1e9999", "[]", "{}"] {
        let raw = query().to_string().replace(
            r#""parameters":{}"#,
            &format!(r#""parameters":{{"n":{scalar}}}"#),
        );
        assert!(read(&raw).is_none());
    }
    let raw = query().to_string().replace(
        r#""parameters":{}"#,
        r#""parameters":{"integer":-0,"float":-0.0}"#,
    );
    let encoded = serde_json::to_string(&read(&raw).unwrap()).unwrap();
    assert!(encoded.contains(r#""integer":0"#));
    assert!(encoded.contains(r#""float":-0.0"#));
}

#[test]
fn insights_chart_metadata_analysis_defaults_match_legacy_models() {
    let mut value = analysis();
    value["request"]["controls"] = json!({"focus":{"description":"Search"}});
    value["request"]["selection"] = json!({"agents":["historical-agent"]});
    let encoded = output(&value);
    assert_eq!(
        encoded["recipe"],
        "canonical-dialogue-v1;ordered-messages;no-tool-content"
    );
    assert_eq!(encoded["device"], "cpu");
    assert_eq!(encoded["precision"], "float64");
    assert_eq!(encoded["excluded_automated_messages"], 0);
    assert!(encoded["embedding_recipe"].is_null());
    assert_eq!(encoded["topic_merges"], json!([]));
    let request = &encoded["request"];
    assert_eq!(request["topic_count"], 8);
    assert_eq!(request["group_count"], "auto");
    assert_eq!(request["controls"]["focus"]["min_similarity"], 0.35);
    assert_eq!(request["controls"]["exclude_runtime_notices"], false);
    assert_eq!(request["limits"]["max_units"], 10000);
    assert!(request["timeline"].is_null());
    assert!(request["time_zone"].is_null());
    assert_eq!(
        encoded["presentation"],
        json!({"show_ungrouped":true,"show_excluded":false,
        "labels":[],"wordcloud_color_mode":"single","word_colors":[]})
    );
    assert_eq!(output(&encoded), encoded);
}

#[test]
fn insights_chart_metadata_analysis_crossfield_and_bounds_checks_are_preserved() {
    for request in [
        json!({"action":"reflection"}),
        json!({"action":"topics","topic_count":"auto"}),
        json!({"action":"topics","selection":{"turns":[]}}),
        json!({"action":"topics","controls":{"acknowledgement_mode":"context"}}),
        json!({"action":"clusters","timeline":{}}),
        json!({"action":"clusters","controls":{"cluster_algorithm":"kmeans"}}),
        json!({"action":"clusters","group_count":3,"controls":{"min_samples":2}}),
        json!({"action":"topics","topic_count":51}),
        json!({"action":"topics","sample_size":0}),
        json!({"action":"topics","seed":4_294_967_296_u64}),
        json!({"action":"topics","limits":{"max_text_bytes":64_000_001}}),
        json!({"action":"topics","controls":{"qualification":{"min_units":0}}}),
        json!({"action":"topics","time_zone":"Mars/Olympus"}),
    ] {
        let mut value = analysis();
        value["request"] = request;
        assert!(!valid(&value), "{value}");
    }
    let mut value = analysis();
    value["request"] = json!({"action":"topics","topic_count":"auto","time_zone":"UTC",
        "controls":{"categories":[{"id":"search","name":"Search","description":"Search"}]}});
    assert!(valid(&value));
    for zone in ["localtime", "posix/UTC", "right/UTC", "posix/Europe/Berlin"] {
        value["request"]["time_zone"] = json!(zone);
        assert!(valid(&value));
        let parsed: Provenance = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(
            serde_json::to_value(parsed).unwrap()["request"]["time_zone"],
            zone
        );
    }
    for zone in [
        "posix/Mars/Olympus",
        "right/unknown",
        "posix/localtime",
        "right/posix/UTC",
    ] {
        value["request"]["time_zone"] = json!(zone);
        assert!(!valid(&value));
    }
    assert!(!mash_model::platform::time_zone::is_time_zone("localtime"));
    value["request"] =
        json!({"action":"clusters","group_count":3,"controls":{"cluster_algorithm":"kmeans"}});
    assert!(valid(&value));
}

#[test]
fn insights_chart_metadata_python_nonblank_and_presentation_invariants_hold() {
    for controls in [
        json!({"focus":{"description":"\u{1c}\u{1f}"}}),
        json!({"exclude_terms":["\u{1d}"]}),
        json!({"label_exclude_terms":[" "]}),
        json!({"categories":[{"id":"a","name":"\u{1e}","description":"x"}]}),
        json!({"categories":[{"id":"a\n","name":"x","description":"x"}]}),
        json!({"focus":{"description":"x","min_similarity":1.01}}),
    ] {
        let mut value = analysis();
        value["request"]["controls"] = controls;
        assert!(!valid(&value));
    }
    for presentation in [
        json!({"labels":[{"signature":"a","label":"x"},{"signature":"a","label":"y"}]}),
        json!({"labels":[{"signature":"a","label":"\u{1f}"}]}),
        json!({"word_colors":[{"term":"x","color":"#00000g"}]}),
        json!({"word_colors":[{"term":"x","color":"#000000"},{"term":"x","color":"#FFFFFF"}]}),
    ] {
        let mut value = analysis();
        value["presentation"] = presentation;
        assert!(!valid(&value));
    }
}

#[test]
fn insights_chart_metadata_requires_objects_and_refuses_unknown_or_duplicate_fields() {
    let mut value = query();
    value["sources"] = json!([["s", "n", 1, "r", 1, "unknown"]]);
    assert!(!valid(&value));
    value = query();
    value["scope"] = json!({"chats":[["s","c"]]});
    assert!(!valid(&value));
    for path in ["selection", "limits", "embeddings", "controls", "timeline"] {
        let mut value = analysis();
        value["request"][path] = json!([]);
        assert!(!valid(&value), "{path}");
    }
    let mut value = analysis();
    value["presentation"] = json!({"labels":[["s","label"]]});
    assert!(!valid(&value));
    let mut value = query();
    value["extra"] = json!(true);
    assert!(!valid(&value));
    let raw = query()
        .to_string()
        .replace(r#""sql":"""#, r#""sql":"","\u0073ql":"""#);
    assert!(read(&raw).is_none());
    let raw = analysis().to_string().replace(
        r#""action":"topics""#,
        r#""action":"topics","action":"topics""#,
    );
    assert!(read(&raw).is_none());
    // Dynamic dictionaries remain dictionaries; only record fields are unique.
    let raw = query()
        .to_string()
        .replace(r#""parameters":{}"#, r#""parameters":{"n":1,"n":2}"#);
    let result = serde_json::to_value(read(&raw).unwrap()).unwrap();
    assert_eq!(result["parameters"]["n"], 2);
}

#[test]
fn insights_chart_metadata_analysis_scope_checks_instants_and_normalizes_dates() {
    let mut value = analysis();
    value["request"]["selection"] = json!({
        "start":"2026W514T12:34+0102", "end":"20261217T123456Z"
    });
    let encoded = output(&value);
    assert_eq!(
        encoded["request"]["selection"]["start"],
        "2026-12-17T12:34:00+01:02"
    );
    assert_eq!(
        encoded["request"]["selection"]["end"],
        "2026-12-17T12:34:56Z"
    );
    value["request"]["selection"] = json!({
        "start":"2026-12-17T12:34:56Z", "end":"2026-12-17T12:34:56+00:00:01.5"
    });
    assert!(!valid(&value));
    value["request"]["selection"] = json!({"start":"2026-12-17T12:34:56"});
    assert!(!valid(&value));
}
