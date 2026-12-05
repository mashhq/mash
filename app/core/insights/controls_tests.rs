use super::{analysis, reports};

fn options(value: serde_json::Value) -> analysis::Options {
    serde_json::from_value(value).unwrap()
}

#[test]
fn analytics_controls_legacy_defaults_and_embedding_requirements() {
    let legacy = options(serde_json::json!({"action":"topics"}));
    assert!(analysis::validate(&legacy).is_ok());
    assert_eq!(
        legacy.controls.topic_algorithm,
        analysis::TopicAlgorithm::Nmf
    );
    assert_eq!(legacy.controls.qualification.min_chats, 1);
    assert!(!legacy.controls.exclude_subagents);
    assert!(!legacy.controls.exclude_runtime_notices);
    let encoded = serde_json::to_value(&legacy).unwrap();
    assert_eq!(encoded["controls"]["category_threshold"], 0.35);
    assert_eq!(encoded["controls"]["qualification"]["min_weight"], 0.0);
}

#[test]
fn analytics_runtime_notice_control_is_strict_and_saved_with_legacy_defaults() {
    let legacy = serde_json::json!({
        "name":"Themes", "collection":"", "sql":null,
        "analysis":{"action":"topics"}, "period":null, "time_zone":"UTC",
        "chart":null, "show_legend":true, "refresh":"manual"
    });
    let mut definition: reports::Definition = serde_json::from_value(legacy).unwrap();
    assert!(
        !definition
            .analysis
            .as_ref()
            .unwrap()
            .controls
            .exclude_runtime_notices
    );
    definition
        .analysis
        .as_mut()
        .unwrap()
        .controls
        .exclude_runtime_notices = true;
    let encoded = serde_json::to_value(definition).unwrap();
    assert_eq!(
        encoded["analysis"]["controls"]["exclude_runtime_notices"],
        true
    );
    let roundtrip: reports::Definition = serde_json::from_value(encoded).unwrap();
    assert!(roundtrip.analysis.unwrap().controls.exclude_runtime_notices);
    for invalid in [
        serde_json::Value::Null,
        serde_json::json!(0),
        serde_json::json!(1),
        serde_json::json!("true"),
        serde_json::json!([]),
    ] {
        assert!(
            serde_json::from_value::<analysis::Options>(serde_json::json!({
                "action":"topics", "controls":{"exclude_runtime_notices":invalid}
            }))
            .is_err()
        );
    }
    let schema = serde_json::to_value(schemars::schema_for!(analysis::Query)).unwrap();
    let field = &schema["$defs"]["Controls"]["properties"]["exclude_runtime_notices"];
    assert_eq!(field["type"], "boolean");
    assert_eq!(field["default"], false);
}

#[test]
fn analytics_runtime_notice_counts_default_and_reject_invalid_wire_values() {
    let legacy: analysis::PreparationChanges = serde_json::from_value(serde_json::json!({
        "removed_paths":1, "repeated_paragraphs":2, "affected_units":3
    }))
    .unwrap();
    assert_eq!(legacy.runtime_notices, 0);
    assert_eq!(legacy.repeated_paragraphs, 2);
    for count in [0, 17, u64::MAX] {
        let changes: analysis::PreparationChanges = serde_json::from_value(serde_json::json!({
            "runtime_notices":count, "affected_units":3
        }))
        .unwrap();
        assert_eq!(changes.runtime_notices, count);
        let encoded = serde_json::to_value(changes).unwrap();
        assert_eq!(encoded["runtime_notices"], count);
        assert_eq!(encoded["affected_units"], 3);
    }
    for invalid in [
        serde_json::Value::Null,
        serde_json::json!(-1),
        serde_json::json!(1.5),
        serde_json::json!(true),
        serde_json::json!("1"),
    ] {
        assert!(
            serde_json::from_value::<analysis::PreparationChanges>(serde_json::json!({
                "runtime_notices":invalid
            }))
            .is_err()
        );
    }
    assert!(
        serde_json::from_value::<analysis::PreparationChanges>(serde_json::json!({
            "runtime_notices":1, "unknown_count":2
        }))
        .is_err()
    );
}

#[test]
fn analytics_controls_validate_bounds_and_unicode_lengths() {
    for controls in [
        serde_json::json!({"exclude_terms":[" "]}),
        serde_json::json!({"exclude_terms":["a".repeat(201)]}),
        serde_json::json!({"label_exclude_terms":vec!["word";101]}),
        serde_json::json!({"focus":{"description":" ","min_similarity":0.3}}),
        serde_json::json!({"focus":{"description":"search","min_similarity":1.01}}),
        serde_json::json!({"qualification":{"min_chats":0}}),
        serde_json::json!({"qualification":{"min_projects":100_001}}),
        serde_json::json!({"qualification":{"min_days":100_001}}),
        serde_json::json!({"qualification":{"min_weight":-0.1}}),
        serde_json::json!({"category_threshold":1.1}),
        serde_json::json!({"min_cluster_size":1}),
        serde_json::json!({"min_samples":0}),
    ] {
        let request = options(serde_json::json!({"action":"topics","controls":controls}));
        assert!(analysis::validate(&request).is_err(), "{controls}");
    }
    let mut request = options(serde_json::json!({"action":"topics","controls":{
        "exclude_terms":["é".repeat(200)],
        "focus":{"description":"検索","min_similarity":0.0}
    }}));
    assert!(analysis::validate(&request).is_ok());
    request.controls.category_threshold = f64::NAN;
    assert!(analysis::validate(&request).is_err());
    request.controls.category_threshold = 0.35;
    request.controls.qualification.min_weight = f64::INFINITY;
    assert!(analysis::validate(&request).is_err());
}

#[test]
fn analytics_controls_categories_validate_identity_and_examples() {
    let category = serde_json::json!({"id":"search","name":"Search","description":"Retrieval","examples":["Indexing performance"]});
    let mut request = options(
        serde_json::json!({"action":"topics","controls":{"categories":[category.clone()]}}),
    );
    assert!(analysis::validate(&request).is_ok());
    request
        .controls
        .categories
        .push(request.controls.categories[0].clone());
    assert!(analysis::validate(&request).is_err());
    for (field, value) in [
        ("id", serde_json::json!("bad\nidentity")),
        ("id", serde_json::json!("a".repeat(129))),
        ("name", serde_json::json!(" ")),
        ("description", serde_json::json!("a".repeat(4001))),
        ("examples", serde_json::json!([" "])),
        ("examples", serde_json::json!(vec!["example"; 21])),
    ] {
        let mut invalid = category.clone();
        invalid[field] = value;
        let request =
            options(serde_json::json!({"action":"topics","controls":{"categories":[invalid]}}));
        assert!(analysis::validate(&request).is_err());
    }
}

#[test]
fn analytics_controls_reject_conflicting_cluster_algorithms() {
    for (algorithm, count, valid) in [
        ("auto", serde_json::json!("auto"), true),
        ("auto", serde_json::json!(3), true),
        ("hdbscan", serde_json::json!("auto"), true),
        ("hdbscan", serde_json::json!(3), false),
        ("kmeans", serde_json::json!("auto"), false),
        ("kmeans", serde_json::json!(3), true),
    ] {
        let request = options(
            serde_json::json!({"action":"clusters","group_count":count,"controls":{"cluster_algorithm":algorithm}}),
        );
        assert_eq!(analysis::validate(&request).is_ok(), valid);
    }
    let request = options(
        serde_json::json!({"action":"clusters","group_count":3,"controls":{"min_samples":2}}),
    );
    assert!(analysis::validate(&request).is_err());
    let request = options(
        serde_json::json!({"action":"clusters","controls":{"categories":[{"id":"a","name":"A","description":"Category"}]}}),
    );
    assert!(analysis::validate(&request).is_err());
}

#[test]
fn analytics_report_presentation_is_bounded_and_preserved() {
    let mut presentation: reports::AnalysisPresentation = serde_json::from_value(serde_json::json!({
        "show_ungrouped":false,"show_excluded":true,"labels":[{"signature":"category:a","label":"My category"}]
    })).unwrap();
    assert!(presentation.validate().is_ok());
    let encoded = serde_json::to_value(&presentation).unwrap();
    assert_eq!(encoded["labels"][0]["signature"], "category:a");
    presentation.labels.push(presentation.labels[0].clone());
    assert!(presentation.validate().is_err());
    presentation.labels.pop();
    presentation.labels[0].label = " ".into();
    assert!(presentation.validate().is_err());
}

#[test]
fn analytics_category_result_preserves_scores_qualification_and_exclusions() {
    let topic: analysis::Topic = serde_json::from_value(serde_json::json!({
        "id":"category:a","label":"Search","label_method":"supplied",
        "keywords":["search"],"weighted_units":null,"matched_units":2,
        "signature":"category:a","representative_units":[],
        "qualification":{"status":"excluded","chats":2,"days":1,"projects":1,
            "units":2,"threshold":0.35,"reasons":["min_chats"]}
    }))
    .unwrap();
    assert!(topic.weighted_units.is_none());
    assert_eq!(topic.matched_units, Some(2));
    assert!(matches!(
        topic.qualification.unwrap().status,
        analysis::QualificationStatus::Excluded
    ));
    let schema = serde_json::to_value(schemars::schema_for!(analysis::Query)).unwrap();
    let controls = &schema["$defs"]["Controls"];
    assert!(controls["properties"].get("focus").is_some());
    assert!(controls["properties"].get("categories").is_some());
}

#[test]
fn analytics_export_provenance_preserves_display_settings_and_legacy_defaults() {
    let legacy = serde_json::json!({
        "operation":"topics", "source_revision":"snapshot", "sources":[],
        "executed_at":"2026-12-04T00:00:00Z", "run_id":"run",
        "request":{"action":"topics"}, "input_fingerprint":"input",
        "algorithm":"nmf", "software":{}, "recipe":"recipe", "device":"cpu",
        "precision":"float64"
    });
    let mut provenance: analysis::Provenance = serde_json::from_value(legacy).unwrap();
    assert!(provenance.presentation.show_ungrouped);
    assert!(provenance.presentation.labels.is_empty());
    assert_eq!(
        provenance.presentation.wordcloud_color_mode,
        reports::WordcloudColorMode::Single
    );
    assert!(provenance.presentation.word_colors.is_empty());
    provenance.presentation = reports::AnalysisPresentation {
        show_ungrouped: false,
        show_excluded: true,
        labels: vec![reports::DisplayLabel {
            signature: "category:a".into(),
            label: "Readable name".into(),
        }],
        wordcloud_color_mode: reports::WordcloudColorMode::Multicolor,
        word_colors: vec![reports::WordColor {
            term: "Mashy".into(),
            color: "#aB12Ef".into(),
        }],
    };
    let encoded = serde_json::to_value(provenance).unwrap();
    let roundtrip: analysis::Provenance = serde_json::from_value(encoded).unwrap();
    assert!(!roundtrip.presentation.show_ungrouped);
    assert!(roundtrip.presentation.show_excluded);
    assert_eq!(roundtrip.presentation.labels[0].signature, "category:a");
    assert_eq!(roundtrip.presentation.labels[0].label, "Readable name");
    assert_eq!(
        roundtrip.presentation.wordcloud_color_mode,
        reports::WordcloudColorMode::Multicolor
    );
    assert_eq!(roundtrip.presentation.word_colors[0].term, "Mashy");
    assert_eq!(roundtrip.presentation.word_colors[0].color, "#aB12Ef");
}

#[test]
fn analytics_wordcloud_colors_validate_exact_terms_and_strict_hex() {
    let mut presentation: reports::AnalysisPresentation =
        serde_json::from_value(serde_json::json!({
            "word_colors":[{"term":"Mash","color":"#Ab12eF"},{"term":"mash","color":"#000000"}]
        }))
        .unwrap();
    assert!(presentation.validate().is_ok());
    presentation.word_colors[1].term = "Mash".into();
    assert!(presentation.validate().is_err());
    presentation.word_colors.pop();
    for term in [String::new(), " \n\t".into(), "界".repeat(201)] {
        presentation.word_colors[0].term = term;
        assert!(presentation.validate().is_err());
    }
    presentation.word_colors[0].term = "界".repeat(200);
    assert!(presentation.validate().is_ok());
    for color in [
        "#fff",
        "123456",
        "#12345678",
        "#GG1234",
        "#１２３",
        "#123456\n",
    ] {
        presentation.word_colors[0].color = color.into();
        assert!(presentation.validate().is_err(), "accepted {color:?}");
    }
    presentation.word_colors = (0..100)
        .map(|index| reports::WordColor {
            term: format!("term-{index}"),
            color: "#abcdef".into(),
        })
        .collect();
    assert!(presentation.validate().is_ok());
    presentation.word_colors.push(reports::WordColor {
        term: "overflow".into(),
        color: "#abcdef".into(),
    });
    assert!(presentation.validate().is_err());
    assert!(
        serde_json::from_value::<reports::AnalysisPresentation>(serde_json::json!({
            "wordcloud_color_mode":"rainbow"
        }))
        .is_err()
    );
}

#[test]
fn analytics_wordcloud_colors_saved_definition_and_schema_roundtrip() {
    let legacy = serde_json::json!({
        "name":"Themes", "collection":"", "sql":null,
        "analysis":{"action":"topics"}, "period":null, "time_zone":"UTC",
        "chart":null, "show_legend":true, "refresh":"manual"
    });
    let mut definition: reports::Definition = serde_json::from_value(legacy).unwrap();
    assert_eq!(
        definition.analysis_presentation.wordcloud_color_mode,
        reports::WordcloudColorMode::Single
    );
    assert!(definition.analysis_presentation.word_colors.is_empty());
    definition.analysis_presentation = serde_json::from_value(serde_json::json!({
        "wordcloud_color_mode":"multicolor", "word_colors":[{"term":" Search ","color":"#aBc123"}]
    }))
    .unwrap();
    assert!(definition.analysis_presentation.validate().is_ok());
    let roundtrip: reports::Definition =
        serde_json::from_value(serde_json::to_value(definition).unwrap()).unwrap();
    assert_eq!(
        roundtrip.analysis_presentation.word_colors[0].term,
        " Search "
    );
    assert_eq!(
        roundtrip.analysis_presentation.word_colors[0].color,
        "#aBc123"
    );
    let schema = serde_json::to_value(schemars::schema_for!(reports::Action)).unwrap();
    assert_eq!(
        schema["$defs"]["AnalysisPresentation"]["properties"]["word_colors"]["maxItems"],
        100
    );
    assert_eq!(
        schema["$defs"]["WordColor"]["properties"]["color"]["pattern"],
        "^#[0-9A-Fa-f]{6}$"
    );
}
