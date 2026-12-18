use super::*;

#[test]
fn document_service_decoder_matches_all_genuine_action_shapes_and_defaults() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases: serde_json::Value =
        serde_json::from_str(include_str!("../../actions.json")).unwrap();
    for case in cases["cases"].as_array().unwrap() {
        let body = serde_json::to_vec(
            &serde_json::json!({"operation":"document","request":case["input"]}),
        )
        .unwrap();
        let actual = decode(&body, &work);
        assert_eq!(
            actual.is_ok(),
            case["accepted"].as_bool().unwrap(),
            "{}: {actual:?}",
            case["name"]
        );
        if let Ok(actual) = actual {
            assert!(!actual.question_periods);
            let expected: Action = serde_json::from_value(case["value"].clone()).unwrap();
            assert_eq!(
                serde_json::to_value(actual.request).unwrap(),
                serde_json::to_value(expected).unwrap()
            );
        }
    }
}

#[test]
fn document_service_decoder_preserves_genuine_definition_acceptance_inside_requests() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let references: serde_json::Value =
        serde_json::from_str(include_str!("../../oracles.json")).unwrap();
    for case in references["definitions"].as_array().unwrap() {
        let body = serde_json::to_vec(&serde_json::json!({"operation":"document",
            "request":{"action":"save","definition":case["input"]}}))
        .unwrap();
        assert_eq!(
            decode(&body, &work).is_ok(),
            case["accepted"].as_bool().unwrap(),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn document_service_decoder_refuses_ambiguous_envelopes_and_nested_record_arrays() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for body in [
        r#"["document",{"action":"list"},false]"#,
        r#"{"operation":"document","request":{"action":"list"},"question_periods":null}"#,
        r#"{"operation":"document","request":{"action":"list"},"extra":true}"#,
        r#"{"operation":"document","request":{"action":"list","action":"list"}}"#,
        r#"{"operation":"document","operation":"document","request":{"action":"list"}}"#,
        r#"{"operation":"document","request":{"action":"month","preset":["2026-11-01","UTC"]}}"#,
        r#"{"operation":"document","request":{"action":"save","definition":{"name":"Review","time_zone":"UTC","scope":[null,null,null,null,null,true]}}}"#,
        r#"{"operation":"document","request":{"action":"save","definition":{"name":"Review","time_zone":"UTC","sections":[{"type":"builtin","id":"summary","kind":"summary","enabled":true,"enabled":true}]}}}"#,
    ] {
        assert!(decode(body.as_bytes(), &work).is_err(), "{body}");
    }
    let valid =
        br#"{"operation":"doc\u0075ment","request":{"action":"list"},"question_periods":true}"#;
    assert!(decode(valid, &work).unwrap().question_periods);
}

#[test]
fn document_service_pinned_chart_nested_records_cannot_use_serde_positional_shapes() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let body = serde_json::json!({"operation":"document","request":{"action":"save","definition":{
        "name":"Review","time_zone":"UTC","sections":[{"type":"chart","id":"chart",
        "chart_id":"a".repeat(32),"chart_revision":1,"definition":{"name":"Chart","sql":"select 1",
        "analysis_presentation":{"labels":[{"signature":"s","label":"Label"}]}}}]
    }}});
    assert!(decode(&serde_json::to_vec(&body).unwrap(), &work).is_ok());
    for field in ["analysis_presentation", "selection", "chart", "period"] {
        let mut malformed = body.clone();
        malformed["request"]["definition"]["sections"][0]["definition"][field] =
            serde_json::json!([]);
        assert!(
            decode(&serde_json::to_vec(&malformed).unwrap(), &work).is_err(),
            "{field}"
        );
    }
    let mut malformed = body;
    malformed["request"]["definition"]["sections"][0]["definition"]["analysis_presentation"]["labels"]
        [0] = serde_json::json!(["s", "Label"]);
    assert!(decode(&serde_json::to_vec(&malformed).unwrap(), &work).is_err());
}
