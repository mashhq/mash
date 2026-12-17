use super::{Provenance, ResultSet};
use crate::analytics::Scalar;
use serde_json::{Value, json};

fn query_result() -> Value {
    json!({
        "columns":[{"name":"value","type":"numeric"}],
        "rows":[[null],[true],[i64::MIN],[i64::MAX],[1.25],["12345678901234567890.12345678901234567890"]],
        "truncated":false,
        "provenance":{
            "source_revision":"revision","sources":[],"sql":"SELECT value",
            "parameters":{"maximum":i64::MAX,"exact":"12345678901234567890.12345678901234567890"},
            "executed_at":"2026-12-01T00:00:00Z","scope":null,"excluded_undated_messages":0
        },
        "visualization":null,"warnings":["bounded result"]
    })
}

#[test]
fn insights_result_query_wire_preserves_exact_scalars_and_provenance() {
    let wire = query_result();
    let result: ResultSet = serde_json::from_value(wire.clone()).unwrap();
    assert!(matches!(result.provenance, Provenance::Query(_)));
    assert_eq!(result.rows[2][0], Scalar::Integer(i64::MIN));
    assert_eq!(result.rows[3][0], Scalar::Integer(i64::MAX));
    assert_eq!(result.rows[4][0], Scalar::Number(1.25));
    assert_eq!(
        result.rows[5][0],
        Scalar::Text("12345678901234567890.12345678901234567890".into())
    );
    let encoded = serde_json::to_string(&result).unwrap();
    assert!(encoded.contains("9223372036854775807"));
    assert!(encoded.contains("-9223372036854775808"));
    assert_eq!(serde_json::from_str::<Value>(&encoded).unwrap(), wire);
    let decoded: ResultSet = serde_json::from_str(&encoded).unwrap();
    assert_eq!(serde_json::to_value(decoded).unwrap(), wire);
}

#[test]
fn insights_result_analysis_provenance_keeps_shared_metadata_and_defaults() {
    let mut wire = query_result();
    wire["provenance"] = json!({
        "operation":"topics","source_revision":"revision","sources":[],
        "executed_at":"2026-12-01T00:00:00Z","run_id":"run",
        "request":{"action":"topics"},"input_fingerprint":"fingerprint",
        "algorithm":"nmf","software":{},"recipe":"recipe",
        "embedding_recipe":null,"embedding_model":null,"device":"cpu","precision":"float64"
    });
    let result: ResultSet = serde_json::from_value(wire).unwrap();
    let Provenance::Analysis(provenance) = &result.provenance else {
        panic!("analysis provenance must retain its wire variant");
    };
    assert_eq!(provenance.algorithm, "nmf");
    assert_eq!(provenance.input_fingerprint, "fingerprint");
    let encoded = serde_json::to_value(result).unwrap();
    assert_eq!(
        encoded["provenance"]["presentation"]["show_ungrouped"],
        true
    );
    assert!(
        encoded["provenance"]
            .get("excluded_undated_messages")
            .is_none()
    );
    let roundtrip: ResultSet = serde_json::from_value(encoded.clone()).unwrap();
    assert_eq!(serde_json::to_value(roundtrip).unwrap(), encoded);
}

#[test]
fn insights_result_existing_required_fields_and_strict_objects_are_unchanged() {
    for field in ["columns", "rows", "truncated", "provenance", "warnings"] {
        let mut wire = query_result();
        wire.as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<ResultSet>(wire).is_err(),
            "{field}"
        );
    }
    let mut wire = query_result();
    wire.as_object_mut().unwrap().remove("visualization");
    let result: ResultSet = serde_json::from_value(wire).unwrap();
    assert!(result.visualization.is_none());
    assert_eq!(
        serde_json::to_value(result).unwrap()["visualization"],
        Value::Null
    );
    for key in ["unknown", "vega", "vega_lite"] {
        let mut wire = query_result();
        wire[key] = json!({});
        assert!(serde_json::from_value::<ResultSet>(wire).is_err());
    }
    let mut wire = query_result();
    wire["provenance"]["unknown"] = json!(true);
    assert!(serde_json::from_value::<ResultSet>(wire).is_err());
}

#[test]
fn insights_result_chart_wire_and_public_schema_preserve_null_and_omission() {
    let mut wire = query_result();
    wire["visualization"] = json!({
        "type":"bar","x":"label","y":"value","color":null,
        "color_domain":null,"title":null
    });
    let result: ResultSet = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(result).unwrap(), wire);
    let schema = serde_json::to_value(schemars::schema_for!(ResultSet)).unwrap();
    assert_eq!(schema["title"], "ResultSet");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["required"],
        json!(["columns", "rows", "truncated", "provenance", "warnings"])
    );
    assert_eq!(schema["$defs"]["Column"]["additionalProperties"], false);
    assert_eq!(
        schema["$defs"]["Chart"]["properties"]["type"]["$ref"],
        "#/$defs/ChartKind"
    );
}
