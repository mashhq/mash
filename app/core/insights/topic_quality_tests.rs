use super::{analysis, reports};
use serde_json::{Value, json};

fn coverage() -> Value {
    json!({
        "selected_units":2, "empty_units":0, "eligible_units":1, "sampled_out_units":0,
        "attempted_units":1, "unusable_units":0, "analysed_units":1,
        "unknown_time_messages":0, "selected_messages":2, "text_bytes":20, "sampled":false
    })
}

fn provenance() -> Value {
    json!({
        "operation":"topics", "source_revision":"snapshot", "sources":[],
        "executed_at":"2026-12-05T00:00:00Z", "run_id":"derived-run",
        "request":{"action":"topics"}, "input_fingerprint":"input",
        "algorithm":"nmf", "software":{}, "recipe":"recipe", "device":"cpu",
        "precision":"float64"
    })
}

#[test]
fn analytics_topic_quality_controls_preserve_defaults_and_validate_scope() {
    let legacy: analysis::Options = serde_json::from_value(json!({"action":"topics"})).unwrap();
    assert_eq!(
        legacy.controls.acknowledgement_mode,
        analysis::AcknowledgementMode::Keep
    );
    assert_eq!(legacy.controls.keyword_diversity, 0.0);
    assert_eq!(legacy.controls.qualification.min_units, 1);
    for minimum in [0, 100_001] {
        let mut invalid = legacy.clone();
        invalid.controls.qualification.min_units = minimum;
        assert!(analysis::validate(&invalid).is_err());
    }
    for action in ["preview", "prepare", "topics", "clusters"] {
        for mode in ["keep", "exclude", "context"] {
            for unit in ["chat", "turn"] {
                let request: analysis::Options = serde_json::from_value(json!({
                    "action":action, "unit":unit,
                    "controls":{"acknowledgement_mode":mode, "keyword_diversity":0.7}
                }))
                .unwrap();
                assert_eq!(
                    analysis::validate(&request).is_ok(),
                    mode != "context" || unit == "turn"
                );
                let wire = serde_json::to_value(request).unwrap();
                assert_eq!(wire["controls"]["acknowledgement_mode"], mode);
                assert_eq!(wire["controls"]["keyword_diversity"], 0.7);
            }
        }
    }
    for invalid in [json!(null), json!(true), json!("0.5"), json!([])] {
        assert!(
            serde_json::from_value::<analysis::Controls>(json!({"keyword_diversity":invalid}))
                .is_err()
        );
    }
    for invalid in [-0.1, 1.1, f64::NAN, f64::INFINITY] {
        let mut request = legacy.clone();
        request.controls.keyword_diversity = invalid;
        assert!(analysis::validate(&request).is_err());
    }
    assert!(
        serde_json::from_value::<analysis::Controls>(json!({"acknowledgement_mode":"discard"}))
            .is_err()
    );
    let schema = serde_json::to_value(schemars::schema_for!(analysis::Query)).unwrap();
    assert_eq!(
        schema["$defs"]["AcknowledgementMode"]["enum"],
        json!(["keep", "exclude", "context"])
    );
    let diversity = &schema["$defs"]["Controls"]["properties"]["keyword_diversity"];
    assert_eq!(diversity["minimum"], 0);
    assert_eq!(diversity["maximum"], 1);
    assert_eq!(diversity["default"], 0.0);
}

#[test]
fn analytics_topic_quality_saved_settings_and_count_bounds() {
    let definition: reports::Definition = serde_json::from_value(json!({
        "name":"Themes", "collection":"", "sql":null,
        "analysis":{"action":"topics", "unit":"turn", "controls":{
            "acknowledgement_mode":"context", "keyword_diversity":1.0
        }}, "period":null, "time_zone":"UTC", "chart":null,
        "show_legend":true, "refresh":"manual"
    }))
    .unwrap();
    let encoded = serde_json::to_value(definition).unwrap();
    let roundtrip: reports::Definition = serde_json::from_value(encoded).unwrap();
    let request = roundtrip.analysis.unwrap();
    assert_eq!(
        request.controls.acknowledgement_mode,
        analysis::AcknowledgementMode::Context
    );
    assert_eq!(request.controls.keyword_diversity, 1.0);
    for field in [
        "acknowledgement_messages",
        "contextualized_units",
        "context_unavailable_units",
    ] {
        for count in [0, 7, u64::MAX] {
            let changes: analysis::PreparationChanges =
                serde_json::from_value(json!({field:count})).unwrap();
            assert_eq!(serde_json::to_value(changes).unwrap()[field], count);
        }
        for invalid in [json!(-1), json!(1.5), json!(null), json!(true), json!("1")] {
            assert!(
                serde_json::from_value::<analysis::PreparationChanges>(json!({field:invalid}))
                    .is_err()
            );
        }
    }
    let legacy: analysis::Coverage = serde_json::from_value(coverage()).unwrap();
    assert_eq!(legacy.acknowledgement_excluded_units, 0);
    let mut value = coverage();
    value["acknowledgement_excluded_units"] = json!(u64::MAX);
    assert!(serde_json::from_value::<analysis::Coverage>(value.clone()).is_ok());
    value["acknowledgement_excluded_units"] = json!(-1);
    assert!(serde_json::from_value::<analysis::Coverage>(value).is_err());
}

#[test]
fn analytics_topic_quality_evidence_and_merge_metadata_roundtrip() {
    let reference = json!({"source_id":"local", "chat_id":"chat", "turn_id":"turn-2"});
    let context = json!({"source_id":"local", "chat_id":"chat", "turn_id":"turn-1"});
    let member = json!({
        "ref":reference, "title":"Confirmation", "timestamps":[1],
        "project":"mash", "project_known":true, "context_refs":[context]
    });
    let parsed: analysis::Member = serde_json::from_value(member).unwrap();
    assert_eq!(parsed.project.as_deref(), Some("mash"));
    assert!(parsed.project_known);
    assert_eq!(parsed.context_refs[0].turn_id.as_deref(), Some("turn-1"));
    let mut derived = provenance();
    derived["topic_merges"] = json!([{
        "parent_run_id":"original", "topic_ids":["topic-1", "topic-2"],
        "merged_topic_id":"merged", "label":"Installation", "score_aggregation":"sum",
        "term_aggregation":"support_weighted_stored_terms"
    }]);
    let result = json!({
        "kind":"topics", "format_version":1, "run_id":"derived-run", "unit":"turn", "text":"user",
        "topics":[{
            "id":"merged", "label":"Installation", "label_method":"supplied", "keywords":[],
            "terms":[], "term_basis":"merged_stored_terms", "representative_units":[],
            "qualification":{"status":"qualified", "chats":1, "days":1, "projects":0,
                "units":1, "threshold":0.0, "reasons":[], "projects_complete":false}
        }],
        "units":[], "topic_weights":{}, "coverage":coverage(), "provenance":derived,
        "warnings":[], "charts":{}, "acknowledgement_excluded":[parsed],
        "preparation_changes":{"acknowledgement_messages":1, "contextualized_units":1}
    });
    let parsed: analysis::Result = serde_json::from_value(result).unwrap();
    let encoded = serde_json::to_value(parsed).unwrap();
    assert_eq!(
        encoded["acknowledgement_excluded"][0]["context_refs"][0],
        context
    );
    assert_eq!(
        encoded["topics"][0]["qualification"]["projects_complete"],
        false
    );
    assert_eq!(encoded["topics"][0]["term_basis"], "merged_stored_terms");
    assert_eq!(
        encoded["provenance"]["topic_merges"][0]["parent_run_id"],
        "original"
    );
    assert_eq!(
        encoded["provenance"]["topic_merges"][0]["score_aggregation"],
        "sum"
    );
    assert!(serde_json::from_value::<analysis::Result>(encoded).is_ok());
    let legacy: analysis::Provenance = serde_json::from_value(provenance()).unwrap();
    assert!(legacy.topic_merges.is_empty());
    let legacy: analysis::Member = serde_json::from_value(json!({
        "ref":reference, "title":"Confirmation", "timestamps":[]
    }))
    .unwrap();
    assert!(!legacy.project_known);
    assert!(legacy.context_refs.is_empty());
}

#[test]
fn analytics_topic_quality_prepared_exclusion_evidence_roundtrip() {
    let excluded = json!({
        "ref":{"source_id":"local", "chat_id":"chat", "turn_id":"turn"},
        "title":"Acknowledgement", "content":"", "fingerprint":"excluded",
        "timestamps":[], "context_refs":[]
    });
    let prepared = json!({
        "kind":"prepare", "source_revision":"snapshot", "unit":"turn", "text":"user",
        "coverage":coverage(), "sources":[], "units":[], "acknowledgement_excluded":[excluded]
    });
    let parsed: analysis::Result = serde_json::from_value(prepared).unwrap();
    let wire = serde_json::to_value(parsed).unwrap();
    assert_eq!(wire["acknowledgement_excluded"][0]["content"], "");
    assert_eq!(
        wire["acknowledgement_excluded"][0]["ref"]["turn_id"],
        "turn"
    );
    let clusters = json!({
        "kind":"clusters", "format_version":1, "run_id":"run", "unit":"turn", "text":"user",
        "coverage":coverage(), "provenance":provenance(), "clusters":[], "membership":[],
        "ungrouped_count":0, "warnings":[], "charts":{}, "acknowledgement_excluded":[]
    });
    assert!(serde_json::from_value::<analysis::Result>(clusters).is_ok());
}
