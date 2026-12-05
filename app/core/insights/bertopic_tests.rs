use super::{analysis, reports};

fn assignment_result() -> serde_json::Value {
    let reference = serde_json::json!({"source_id":"local", "chat_id":"chat-1"});
    serde_json::json!({
        "kind":"topics", "format_version":1, "run_id":"run", "unit":"chat", "text":"user",
        "topics":[{
            "id":"topic-1", "label":"Search", "label_method":"keywords",
            "keywords":["search"], "terms":[{"term":"search", "weight":1.0}],
            "weighted_units":null, "matched_units":1, "representative_units":[reference],
            "signature":"assignment-signature"
        }],
        "units":[{"ref":reference, "title":"Search discussion", "timestamps":[1]}],
        "topic_weights":{"topic-1":[1.0]}, "score_kind":"assignment",
        "coverage":{
            "selected_units":1, "empty_units":0, "eligible_units":1, "sampled_out_units":0,
            "attempted_units":1, "unusable_units":0, "analysed_units":1,
            "unknown_time_messages":0, "selected_messages":1, "text_bytes":20, "sampled":false
        },
        "provenance":{
            "operation":"topics", "source_revision":"snapshot", "sources":[],
            "executed_at":"2026-12-04T00:00:00Z", "run_id":"run",
            "request":{"action":"topics", "topic_count":1, "controls":{"topic_algorithm":"bertopic"}},
            "input_fingerprint":"input", "algorithm":"bertopic-kmeans-ctfidf",
            "software":{"bertopic":"0.17.4"}, "recipe":"canonical-dialogue-v1",
            "embedding_recipe":"installed-recipe", "embedding_model":"installed-model",
            "device":"cpu", "precision":"float64"
        },
        "warnings":[], "charts":{}
    })
}

#[test]
fn analytics_bertopic_request_preserves_categories_and_legacy_defaults() {
    let mut request: analysis::Options = serde_json::from_value(serde_json::json!({
        "action":"topics", "controls":{
            "topic_algorithm":"bertopic",
            "categories":[{"id":"search", "name":"Search", "description":"Retrieval"}]
        }
    }))
    .unwrap();
    assert!(analysis::validate(&request).is_ok());
    assert_eq!(
        request.controls.topic_algorithm,
        analysis::TopicAlgorithm::Bertopic
    );
    let encoded = serde_json::to_value(&request).unwrap();
    assert_eq!(encoded["controls"]["topic_algorithm"], "bertopic");
    assert_eq!(encoded["controls"]["categories"][0]["id"], "search");
    request.controls = analysis::Controls::default();
    assert_eq!(
        request.controls.topic_algorithm,
        analysis::TopicAlgorithm::Nmf
    );
    for invalid in ["BERTopic", "bert_topic", "unknown"] {
        assert!(
            serde_json::from_value::<analysis::Options>(serde_json::json!({
                "action":"topics", "controls":{"topic_algorithm":invalid}
            }))
            .is_err()
        );
    }
    let schema = serde_json::to_value(schemars::schema_for!(analysis::Query)).unwrap();
    assert_eq!(
        schema["$defs"]["TopicAlgorithm"]["enum"],
        serde_json::json!(["nmf", "lda", "bertopic"])
    );
    assert_eq!(
        schema["$defs"]["Controls"]["properties"]["topic_algorithm"]["default"],
        "nmf"
    );
}

#[test]
fn analytics_bertopic_automatic_counts_validate_and_preserve_fixed_defaults() {
    for (algorithm, count, categories, valid) in [
        ("bertopic", serde_json::json!("auto"), false, true),
        ("nmf", serde_json::json!("auto"), false, false),
        ("lda", serde_json::json!("auto"), false, false),
        ("nmf", serde_json::json!("auto"), true, true),
        ("bertopic", serde_json::json!(1), false, true),
        ("bertopic", serde_json::json!(50), false, true),
        ("bertopic", serde_json::json!(0), false, false),
        ("bertopic", serde_json::json!(51), false, false),
    ] {
        let categories = if categories {
            serde_json::json!([{"id":"search", "name":"Search", "description":"Retrieval"}])
        } else {
            serde_json::json!([])
        };
        let request: analysis::Options = serde_json::from_value(serde_json::json!({
            "action":"topics", "topic_count":count,
            "controls":{"topic_algorithm":algorithm, "categories":categories}
        }))
        .unwrap();
        assert_eq!(analysis::validate(&request).is_ok(), valid);
        assert_eq!(serde_json::to_value(request).unwrap()["topic_count"], count);
    }
    for invalid in [
        serde_json::json!("automatic"),
        serde_json::json!(1.5),
        serde_json::json!(true),
        serde_json::Value::Null,
    ] {
        assert!(
            serde_json::from_value::<analysis::Options>(serde_json::json!({
                "action":"topics", "topic_count":invalid
            }))
            .is_err()
        );
    }
    let legacy: analysis::Options =
        serde_json::from_value(serde_json::json!({"action":"topics"})).unwrap();
    assert_eq!(serde_json::to_value(legacy).unwrap()["topic_count"], 8);
    let schema = serde_json::to_value(schemars::schema_for!(analysis::Query)).unwrap();
    assert_eq!(
        schema["$defs"]["Options"]["properties"]["topic_count"]["default"],
        8
    );
}

#[test]
fn analytics_bertopic_assignment_result_and_saved_report_roundtrip() {
    let result: analysis::Result = serde_json::from_value(assignment_result()).unwrap();
    let mut encoded = serde_json::to_value(&result).unwrap();
    assert_eq!(encoded["score_kind"], "assignment");
    assert_eq!(
        encoded["topic_weights"]["topic-1"],
        serde_json::json!([1.0])
    );
    assert_eq!(
        encoded["topics"][0]["weighted_units"],
        serde_json::Value::Null
    );
    assert_eq!(encoded["topics"][0]["matched_units"], 1);
    assert_eq!(
        encoded["topics"][0]["representative_units"][0]["chat_id"],
        "chat-1"
    );
    assert_eq!(
        encoded["provenance"]["embedding_recipe"],
        "installed-recipe"
    );
    encoded["provenance"]["request"]["topic_count"] = serde_json::json!("auto");
    let saved: reports::Saved = serde_json::from_value(serde_json::json!({
        "format_version":1, "id":"report", "revision":1,
        "created_at":"2026-12-04T00:00:00Z", "updated_at":"2026-12-04T00:00:00Z",
        "definition":{
            "name":"Semantic themes", "collection":"", "sql":null,
            "analysis":encoded["provenance"]["request"], "period":null,
            "time_zone":"UTC", "chart":null, "show_legend":true, "refresh":"on_open"
        },
        "result":encoded, "needs_refresh":false
    }))
    .unwrap();
    let roundtrip: reports::Saved =
        serde_json::from_value(serde_json::to_value(saved).unwrap()).unwrap();
    let options = roundtrip.definition.analysis.unwrap();
    assert_eq!(
        options.controls.topic_algorithm,
        analysis::TopicAlgorithm::Bertopic
    );
    assert!(matches!(
        options.topic_count,
        analysis::GroupCount::Automatic(_)
    ));
    let Some(reports::ReportResult::Analysis(result)) = roundtrip.result else {
        panic!("expected a saved analysis result");
    };
    assert!(matches!(
        *result,
        analysis::Result::Topics {
            score_kind: analysis::ScoreKind::Assignment,
            ..
        }
    ));
}

#[test]
fn analytics_bertopic_result_keeps_old_score_defaults_and_rejects_unknown_kinds() {
    let mut legacy = assignment_result();
    legacy.as_object_mut().unwrap().remove("score_kind");
    legacy["provenance"]["request"]["controls"] = serde_json::json!({});
    let result: analysis::Result = serde_json::from_value(legacy.clone()).unwrap();
    let encoded = serde_json::to_value(result).unwrap();
    assert_eq!(encoded["score_kind"], "mixture");
    assert_eq!(
        encoded["provenance"]["request"]["controls"]["topic_algorithm"],
        "nmf"
    );
    for score in ["mixture", "cosine_similarity", "assignment"] {
        legacy["score_kind"] = serde_json::json!(score);
        assert!(serde_json::from_value::<analysis::Result>(legacy.clone()).is_ok());
    }
    legacy["score_kind"] = serde_json::json!("probability");
    assert!(serde_json::from_value::<analysis::Result>(legacy).is_err());
    let schema = serde_json::to_value(schemars::schema_for!(analysis::Result)).unwrap();
    assert_eq!(
        schema["$defs"]["ScoreKind"]["enum"],
        serde_json::json!(["mixture", "cosine_similarity", "assignment"])
    );
}
