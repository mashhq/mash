use super::*;
use serde_json::{Value, json};

pub(in crate::insights) fn request() -> Value {
    json!({"operation":"chart","result":{
        "columns":[{"name":"category","type":"TEXT"},{"name":"value","type":"NUMERIC"}],
        "rows":[["one","1.000000000000000000000000001"]],
        "provenance":{"source_revision":"r1","sources":[],"sql":"select value","parameters":{},"executed_at":"time"}
    },"chart":{"type":"bar","x":"category","y":"value"}})
}

fn answer(request: &Value) -> Value {
    serde_json::from_slice(&execute(&serde_json::to_vec(request).unwrap())).unwrap()
}

#[test]
fn insights_chart_records_require_objects_not_positional_arrays() {
    for (field, replacement) in [
        ("result", json!([])),
        ("limits", json!([1000, 1_000_000, 10_000])),
        (
            "columns",
            json!([["category", "TEXT"], ["value", "NUMERIC"]]),
        ),
    ] {
        let mut input = request();
        if field == "columns" {
            input["result"][field] = replacement;
        } else {
            input[field] = replacement;
        }
        assert_eq!(
            answer(&input)["error"]["code"],
            "invalid_request",
            "{field}"
        );
    }
    let input = request();
    let positional = json!(["chart", input["result"], input["chart"], {}]);
    assert_eq!(answer(&positional)["error"]["code"], "invalid_request");
}

#[test]
fn insights_chart_normalizes_old_defaults_and_preserves_exact_cells() {
    let mut input = request();
    input["result"]["rows"][0][0] = json!(i64::MAX);
    let result = answer(&input);
    assert_eq!(result["ok"], true);
    assert_eq!(result["result"]["rows"], input["result"]["rows"]);
    assert_eq!(result["result"]["truncated"], false);
    assert_eq!(result["result"]["warnings"], json!([]));
    assert_eq!(result["result"]["visualization"]["orientation"], "vertical");
    assert_eq!(result["result"]["visualization"]["overflow"], false);
    for key in [
        "facet",
        "layout",
        "bins",
        "normalize",
        "x_end",
        "tooltip",
        "title",
        "x_title",
        "y_title",
    ] {
        assert!(
            result["result"]["visualization"]
                .get(key)
                .unwrap()
                .is_null(),
            "{key}"
        );
    }
    assert_eq!(result["result"]["provenance"]["source_revision"], "r1");
    assert_eq!(result["result"]["provenance"]["sql"], "select value");
}

#[test]
fn insights_chart_accepts_escaped_json_names_and_values_without_changing_meaning() {
    let input = serde_json::to_string(&request()).unwrap();
    let escaped = input
        .replace("category", r"\u0063ategory")
        .replace(r#""operation":"chart""#, r#""operation":"ch\u0061rt""#)
        .replace(r#""x":""#, r#""\u0078":""#);
    let output: Value = serde_json::from_slice(&execute(escaped.as_bytes())).unwrap();
    assert_eq!(output["ok"], true);
    assert_eq!(output["result"]["visualization"]["x"], "category");
}

#[test]
fn insights_chart_refuses_duplicate_record_fields_including_escaped_hint_keys() {
    let input = serde_json::to_string(&request()).unwrap();
    for duplicate in [
        r#""x":"category","x":"category""#,
        r#""x":"category","\u0078":"category""#,
    ] {
        let raw = input.replace(r#""x":"category""#, duplicate);
        let output: Value = serde_json::from_slice(&execute(raw.as_bytes())).unwrap();
        assert_eq!(output["error"]["code"], "invalid_request");
    }
}

#[test]
fn insights_chart_json_boundary_preserves_typed_categories_and_signed_zero() {
    let mut input = request();
    input["chart"]["type"] = json!("pie");
    input["result"]["rows"] = json!([
        [1, 1],
        [1.0, 1],
        [true, 1],
        [-0.0, 1],
        [0.0, 1],
        ["1", 1],
        [0, 1]
    ]);
    let output = answer(&input);
    assert_eq!(output["ok"], true);
    let rows = &output["result"]["rows"];
    assert!(rows[0][0].is_i64());
    assert!(rows[1][0].is_f64());
    assert!(rows[2][0].is_boolean());
    assert_eq!(rows[3][0].as_f64().unwrap().to_bits(), (-0.0_f64).to_bits());
    assert_eq!(rows[4][0].as_f64().unwrap().to_bits(), 0.0_f64.to_bits());
    assert_eq!(rows[5][0], "1");
    assert!(rows[6][0].is_i64());
}

#[test]
fn insights_chart_integer_negative_zero_keeps_python_category_identity() {
    let mut input = request();
    input["chart"]["type"] = json!("pie");
    input["result"]["rows"] = json!([["negative-integer-zero", 1], [0, 1]]);
    let raw = serde_json::to_string(&input)
        .unwrap()
        .replace(r#""negative-integer-zero""#, "-0");
    let output: Value = serde_json::from_slice(&execute(raw.as_bytes())).unwrap();
    assert_eq!(output["error"]["code"], "invalid_chart");
    // Both integer tokens name category int0; -0.0 remains a distinct float.
    let raw = raw.replace("[-0,1]", "[-0.0,1]");
    let output: Value = serde_json::from_slice(&execute(raw.as_bytes())).unwrap();
    assert_eq!(output["ok"], true);
}

#[test]
fn insights_chart_distinguishes_request_schema_from_chart_predicate_errors() {
    for path in ["orientation", "overflow"] {
        let mut input = request();
        input["chart"][path] = Value::Null;
        assert_eq!(answer(&input)["error"]["code"], "invalid_request");
    }
    let mut input = request();
    input["unknown"] = json!(true);
    assert_eq!(answer(&input)["error"]["code"], "invalid_request");
    let mut input = request();
    input["result"]["rows"][0][1] = json!({"not":"scalar"});
    assert_eq!(answer(&input)["error"]["code"], "invalid_request");
    let mut input = request();
    input["chart"]["x"] = json!("missing");
    assert_eq!(answer(&input)["error"]["code"], "invalid_chart");
    let mut input = request();
    input["chart"]["x"] = json!("");
    assert_eq!(answer(&input)["error"]["code"], "invalid_request");
    let mut input = request();
    input["result"]["visualization"] = json!({"type":"bar","x":"","y":"value"});
    assert_eq!(answer(&input)["error"]["code"], "invalid_request");
}

#[test]
fn insights_chart_validates_late_rows_before_output_truncation_and_ignores_max_rows() {
    let mut input = request();
    input["result"]["rows"] = json!([["one", 1], ["two", 2], ["three", 3]]);
    input["limits"] = json!({"max_rows":1});
    assert_eq!(
        answer(&input)["result"]["rows"].as_array().unwrap().len(),
        3
    );
    input["result"]["rows"] = json!([["a".repeat(2000), 1], ["last", "NaN"]]);
    input["limits"] = json!({"max_bytes":1024});
    assert_eq!(answer(&input)["error"]["code"], "invalid_chart");
}

#[test]
fn insights_chart_byte_limit_covers_full_envelope_and_keeps_only_prefix() {
    let mut input = request();
    input["result"]["rows"] = json!([["a".repeat(1000), 1], ["second", 2], ["third", 3]]);
    let full = execute(&serde_json::to_vec(&input).unwrap());
    assert!(full.len() > 1024);
    input["limits"] = json!({"max_bytes":full.len()});
    assert_eq!(
        execute(&serde_json::to_vec(&input).unwrap()).len(),
        full.len()
    );
    input["limits"]["max_bytes"] = json!(full.len() - 1);
    let bytes = execute(&serde_json::to_vec(&input).unwrap());
    assert!(bytes.len() < full.len());
    let output: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        output["result"]["rows"],
        json!([["a".repeat(1000), 1], ["second", 2]])
    );
    assert_eq!(output["result"]["truncated"], true);
    input["result"]["warnings"] = json!(["metadata".repeat(1000)]);
    input["limits"]["max_bytes"] = json!(1024);
    assert_eq!(answer(&input)["error"]["code"], "result_too_large");
}

#[test]
fn insights_chart_limits_stay_distinct_from_transport_header_deadline() {
    for limits in [
        json!({"max_rows":0}),
        json!({"max_rows":100_001}),
        json!({"max_bytes":1023}),
        json!({"max_bytes":16_000_001}),
        json!({"timeout_ms":0}),
        json!({"timeout_ms":120_001}),
        json!({"timeout_ms":1.0}),
    ] {
        let mut input = request();
        input["limits"] = limits;
        assert_eq!(answer(&input)["error"]["code"], "invalid_request");
    }
}

#[test]
fn insights_chart_operation_keeps_all_eleven_renderer_neutral_kinds() {
    let mut cases = Vec::new();
    for kind in [
        "bar",
        "line",
        "stacked_bar",
        "stacked_area",
        "pie",
        "donut",
        "wordcloud",
    ] {
        let mut input = request();
        input["chart"]["type"] = json!(kind);
        cases.push(input);
    }
    let mut scatter = request();
    scatter["chart"]["type"] = json!("scatter");
    scatter["result"]["columns"][0]["type"] = json!("DOUBLE");
    scatter["result"]["rows"][0][0] = json!(1.5);
    cases.push(scatter);
    let mut heatmap = request();
    heatmap["chart"] = json!({"type":"heatmap","x":"x","y":"y","color":"weight"});
    heatmap["result"]["columns"] = json!([
        {"name":"x","type":"TEXT"},{"name":"y","type":"TEXT"},{"name":"weight","type":"DOUBLE"}]);
    heatmap["result"]["rows"] = json!([["one", "two", 1.5]]);
    cases.push(heatmap);
    let mut range = request();
    range["chart"] = json!({"type":"range_bar","x":"start","x_end":"end","y":"category"});
    range["result"]["columns"] = json!([
        {"name":"start","type":"TIMESTAMP"},{"name":"end","type":"TIMESTAMP"},{"name":"category","type":"TEXT"}]);
    range["result"]["rows"] = json!([["2026-01-01", "2026-02-01", "one"]]);
    cases.push(range);
    let mut histogram = request();
    histogram["chart"] = json!({"type":"histogram","x":"value","bins":[0,1]});
    histogram["result"]["columns"] = json!([{"name":"value","type":"DOUBLE"}]);
    histogram["result"]["rows"] = json!([[0.5]]);
    cases.push(histogram);
    assert_eq!(cases.len(), 11);
    for input in cases {
        let output = answer(&input);
        assert_eq!(output["ok"], true, "{}: {output}", input["chart"]["type"]);
        assert_eq!(
            output["result"]["visualization"]["type"],
            input["chart"]["type"]
        );
        assert_eq!(output["result"]["rows"], input["result"]["rows"]);
    }
}
