use super::*;
use schemars::JsonSchema;
use serde_json::{Value, json};

fn options(value: Value) -> Options {
    serde_json::from_value(value).unwrap()
}

#[test]
fn insights_analysis_legacy_request_defaults_preserve_exact_wire() {
    let request = options(json!({"action":"topics"}));
    assert_eq!(
        serde_json::to_string(&request).unwrap(),
        concat!(
            r#"{"action":"topics","unit":"chat","text":"user","selection":{"chats":null,"turns":null,"start":null,"end":null,"projects":null,"agents":null,"sources":null,"exclude_subagents":false}"#,
            r#","sample_size":null,"seed":0,"limits":{"max_units":10000,"max_text_bytes":8000000,"timeout_ms":120000,"max_response_bytes":1000000}"#,
            r#","topic_count":8,"group_count":"auto","embeddings":{"recipe":"configured","device":"auto"}"#,
            r#","controls":{"topic_algorithm":"nmf","cluster_algorithm":"auto","min_cluster_size":null,"min_samples":null,"projection":"pca""#,
            r#","exclude_subagents":false,"exclude_repeated_paragraphs":false,"exclude_runtime_notices":false,"acknowledgement_mode":"keep""#,
            r#","keyword_diversity":0.0,"exclude_terms":[],"exclude_paths":false,"label_exclude_terms":[],"label_exclude_paths":false,"focus":null,"categories":[],"category_threshold":0.35"#,
            r#","qualification":{"min_units":1,"min_chats":1,"min_days":0,"min_projects":0,"min_weight":0.0}}}"#,
        )
    );
    assert_eq!(Options::reflection().action, Action::Reflection);
    assert!(Options::reflection().action.reflects());
    assert!(!Action::Topics.reflects());
    assert_eq!(
        serde_json::to_value(Options::reflection()).unwrap(),
        serde_json::to_value(options(json!({"action":"reflection"}))).unwrap()
    );
}

#[test]
fn insights_analysis_shared_schema_keeps_public_names_limits_and_enums() {
    assert_eq!(Options::schema_name(), "Options");
    assert_eq!(Query::schema_name(), "Query");
    assert_eq!(Device::schema_name(), "Device");
    assert_eq!(AnalysisPresentation::schema_name(), "AnalysisPresentation");
    let schema = serde_json::to_value(schemars::schema_for!(Query)).unwrap();
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["$defs"]["TopicAlgorithm"]["enum"],
        json!(["nmf", "lda", "bertopic"])
    );
    assert_eq!(
        schema["$defs"]["ClusterAlgorithm"]["enum"],
        json!(["auto", "semantic", "hdbscan", "kmeans"])
    );
    assert_eq!(
        schema["$defs"]["ProjectionMethod"]["enum"],
        json!(["pca", "tsne", "umap"])
    );
    assert_eq!(schema["$defs"]["Device"]["enum"], json!(["auto", "cpu"]));
    assert_eq!(
        schema["$defs"]["Options"]["properties"]["topic_count"]["default"],
        8
    );
    assert_eq!(
        schema["$defs"]["Controls"]["properties"]["exclude_runtime_notices"]["default"],
        false
    );
    assert_eq!(
        schema["$defs"]["Focus"]["properties"]["description"]["maxLength"],
        4000
    );
    let schema = serde_json::to_value(schemars::schema_for!(Topic)).unwrap();
    assert_eq!(schema["properties"]["terms"]["maxItems"], 25);
    assert_eq!(
        schema["$defs"]["TopicTerm"]["properties"]["weight"]["exclusiveMinimum"],
        0
    );
    assert_eq!(
        schema["$defs"]["TopicTerm"]["properties"]["weight"]["maximum"],
        1
    );
}

#[test]
fn insights_analysis_topic_terms_keep_strict_weight_and_count_boundaries() {
    let legacy = json!({
        "id":"topic","label":"Search","label_method":"keywords","keywords":["search"],
        "weighted_units":null,"representative_units":[]
    });
    let topic: Topic = serde_json::from_value(legacy.clone()).unwrap();
    assert!(topic.terms.is_empty());
    assert!(matches!(topic.term_basis, TermBasis::Model));
    for (count, weight, term, valid) in [
        (25, 1.0, "search", true),
        (26, 1.0, "search", false),
        (1, 0.0, "search", false),
        (1, -0.1, "search", false),
        (1, 1.01, "search", false),
        (1, 0.5, "", false),
    ] {
        let mut wire = legacy.clone();
        wire["terms"] = json!(vec![json!({"term":term,"weight":weight}); count]);
        assert_eq!(serde_json::from_value::<Topic>(wire).is_ok(), valid);
    }
    let mut unknown = legacy;
    unknown["unexpected"] = json!(true);
    assert!(serde_json::from_value::<Topic>(unknown).is_err());
}

#[test]
fn insights_analysis_pure_controls_and_presentation_preserve_validation() {
    let mut controls = Controls {
        focus: Some(Focus {
            description: "é".repeat(4000),
            min_similarity: 1.0,
        }),
        ..Controls::default()
    };
    assert!(
        controls
            .validate(Action::Topics, &GroupCount::default())
            .is_ok()
    );
    controls.focus.as_mut().unwrap().description.push('é');
    assert!(
        controls
            .validate(Action::Topics, &GroupCount::default())
            .is_err()
    );
    for value in [f64::NAN, f64::INFINITY, -0.01, 1.01] {
        let controls = Controls {
            keyword_diversity: value,
            ..Controls::default()
        };
        assert!(
            controls
                .validate(Action::Topics, &GroupCount::default())
                .is_err()
        );
    }
    let mut presentation = AnalysisPresentation::default();
    assert!(presentation.validate().is_ok());
    presentation.word_colors.push(WordColor {
        term: "search".into(),
        color: "#Aa09fF".into(),
    });
    assert!(presentation.validate().is_ok());
    presentation.word_colors[0].color = "#00000g".into();
    assert!(presentation.validate().is_err());
    assert!(serde_json::from_value::<AnalysisPresentation>(json!({"extra":true})).is_err());
    let timeline = TimelineOptions::default();
    assert!(timeline.validate(Action::Topics).is_ok());
    assert!(timeline.validate(Action::Clusters).is_err());
}

#[test]
fn insights_analysis_provenance_keeps_zero_omission_and_legacy_display_defaults() {
    let wire = json!({
        "operation":"topics","source_revision":"revision","sources":[],
        "executed_at":"2026-12-01T00:00:00Z","run_id":"run","request":{"action":"topics"},
        "input_fingerprint":"fingerprint","algorithm":"nmf","software":{},
        "recipe":"recipe","embedding_recipe":null,"embedding_model":null,
        "device":"cpu","precision":"float64"
    });
    let provenance: Provenance = serde_json::from_value(wire).unwrap();
    let saved = serde_json::to_value(&provenance).unwrap();
    assert!(saved.get("excluded_undated_messages").is_none());
    assert!(saved.get("excluded_automated_messages").is_none());
    assert!(saved.get("scope").is_none());
    assert_eq!(
        saved["presentation"],
        json!({
            "show_ungrouped":true,"show_excluded":false,"labels":[],
            "wordcloud_color_mode":"single","word_colors":[]
        })
    );
    assert_eq!(saved["topic_merges"], json!([]));
}
