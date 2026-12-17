use super::{Chart, ChartKind, ChartLayout, ChartNormalization, ChartOrientation};
use schemars::JsonSchema;
use serde_json::{Value, json};

fn chart(value: Value) -> Chart {
    serde_json::from_value(value).unwrap()
}

#[test]
fn chart_all_kinds_preserve_exact_serialized_fields() {
    for kind in [
        "stacked_area",
        "bar",
        "line",
        "scatter",
        "heatmap",
        "stacked_bar",
        "wordcloud",
        "range_bar",
        "pie",
        "donut",
        "histogram",
    ] {
        let input = match kind {
            "histogram" => json!({"type":kind,"x":"x","bins":[0.0,1.0]}),
            "range_bar" => json!({"type":kind,"x":"x","y":"y","x_end":"end"}),
            _ => json!({"type":kind,"x":"x","y":"y"}),
        };
        let decoded = chart(input);
        decoded.validate().unwrap();
        let measured = match kind {
            "histogram" => String::new(),
            "range_bar" => ",\"y\":\"y\",\"x_end\":\"end\"".to_owned(),
            _ => ",\"y\":\"y\"".to_owned(),
        };
        let bins = if kind == "histogram" {
            ",\"bins\":[0.0,1.0]"
        } else {
            ""
        };
        assert_eq!(
            serde_json::to_string(&decoded).unwrap(),
            format!(
                "{{\"type\":\"{kind}\",\"x\":\"x\"{measured},\"color\":null,\"color_domain\":null,\"title\":null{bins}}}"
            ),
        );
    }
}

#[test]
fn chart_optional_nulls_defaults_and_unknown_fields_preserve_contract() {
    let minimal = chart(json!({"type":"bar","x":"x","y":"y"}));
    let mut explicit_nulls = serde_json::to_value(&minimal).unwrap();
    for field in [
        "x_end",
        "facet",
        "layout",
        "orientation",
        "tooltip",
        "bins",
        "overflow",
        "normalize",
        "x_title",
        "y_title",
    ] {
        explicit_nulls[field] = Value::Null;
    }
    assert_eq!(
        serde_json::to_value(chart(explicit_nulls)).unwrap(),
        serde_json::to_value(minimal).unwrap()
    );
    for invalid in [
        json!({"type":"bar","x":"x","y":"y","extra":1}),
        json!({"type":"bar","x":"x","y":"y","orientation":"sideways"}),
        json!({"type":"bar","x":"x","y":"y","layout":"grid"}),
        json!({"type":"histogram","x":"x","bins":[0,1],"normalize":"global"}),
        json!({"type":"unknown","x":"x"}),
        json!({"type":"bar","y":"y"}),
    ] {
        assert!(serde_json::from_value::<Chart>(invalid).is_err());
    }
}

#[test]
fn chart_schema_names_definitions_and_limits_remain_public_contract() {
    assert_eq!(Chart::schema_name(), "Chart");
    assert_eq!(ChartKind::schema_name(), "ChartKind");
    assert_eq!(ChartLayout::schema_name(), "ChartLayout");
    assert_eq!(ChartNormalization::schema_name(), "ChartNormalization");
    assert_eq!(ChartOrientation::schema_name(), "ChartOrientation");
    let schema = serde_json::to_value(schemars::schema_for!(Chart)).unwrap();
    assert_eq!(schema["title"], "Chart");
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"], json!(["type", "x"]));
    assert_eq!(
        schema["$defs"]["ChartKind"]["enum"],
        json!([
            "stacked_area",
            "bar",
            "line",
            "scatter",
            "heatmap",
            "stacked_bar",
            "wordcloud",
            "range_bar",
            "pie",
            "donut",
            "histogram",
        ])
    );
    assert_eq!(
        schema["$defs"]["ChartOrientation"]["enum"],
        json!(["vertical", "horizontal"])
    );
    assert_eq!(schema["$defs"]["ChartLayout"]["enum"], json!(["regions"]));
    assert_eq!(
        schema["$defs"]["ChartNormalization"]["enum"],
        json!(["within_color"])
    );
    let properties = &schema["properties"];
    assert_eq!(properties.as_object().unwrap().len(), 16);
    for field in ["x_end", "facet"] {
        assert_eq!(properties[field]["minLength"], 1);
        assert_eq!(properties[field]["maxLength"], 256);
    }
    for field in ["x_title", "y_title"] {
        assert_eq!(properties[field]["maxLength"], 256);
    }
    assert_eq!(properties["bins"]["minItems"], 2);
    assert_eq!(properties["bins"]["maxItems"], 201);
    assert_eq!(properties["tooltip"]["maxItems"], 32);
    assert!(properties["kind"].is_null());
}

#[test]
fn chart_range_and_scatter_validation_preserves_column_boundaries() {
    let mut range = chart(json!({"type":"range_bar","x":"start","y":"row","x_end":"end"}));
    range.x_end = Some("é".repeat(256));
    range.validate().unwrap();
    for end in [
        None,
        Some(String::new()),
        Some(" \t".into()),
        Some("é".repeat(257)),
    ] {
        range.x_end = end;
        assert!(range.validate().is_err());
    }
    let mut scatter = chart(json!({"type":"scatter","x":"x","y":"y","facet":"é".repeat(256)}));
    scatter.validate().unwrap();
    scatter.facet = Some("é".repeat(257));
    assert!(scatter.validate().is_err());
    scatter.facet = Some(String::new());
    assert!(scatter.validate().is_err());
    scatter.facet = None;
    scatter.layout = Some(ChartLayout::Regions);
    assert!(scatter.validate().is_err());
    scatter.color = Some("group".into());
    scatter.validate().unwrap();
    scatter.facet = Some("panel".into());
    assert!(scatter.validate().is_err());
    for invalid in [
        json!({"type":"bar","x":"x","y":"y","x_end":"end"}),
        json!({"type":"bar","x":"x","y":"y","facet":"group"}),
        json!({"type":"bar","x":"x","y":"y","color":"group","layout":"regions"}),
    ] {
        assert!(chart(invalid).validate().is_err());
    }
}

#[test]
fn chart_histogram_validation_rejects_nonfinite_edges_and_option_mismatches() {
    let mut histogram = chart(json!({"type":"histogram","x":"x","bins":[0,1]}));
    histogram.validate().unwrap();
    histogram.bins = Some((0..201).map(f64::from).collect());
    histogram.validate().unwrap();
    for edges in [
        vec![],
        vec![0.0],
        vec![1.0, 1.0],
        vec![1.0, 0.0],
        vec![0.0, f64::NAN],
        vec![0.0, f64::INFINITY],
        vec![f64::NEG_INFINITY, 0.0],
        (0..202).map(f64::from).collect(),
    ] {
        histogram.bins = Some(edges);
        assert!(histogram.validate().is_err());
    }
    for invalid in [
        json!({"type":"histogram","x":"x"}),
        json!({"type":"histogram","x":"x","bins":[0,1],"y":"count"}),
        json!({"type":"histogram","x":"x","bins":[0,1],"tooltip":[]}),
        json!({"type":"bar","x":"x"}),
        json!({"type":"bar","x":"x","y":"y","bins":[0,1]}),
        json!({"type":"bar","x":"x","y":"y","overflow":true}),
        json!({"type":"bar","x":"x","y":"y","normalize":"within_color"}),
        json!({"type":"line","x":"x","y":"y","orientation":"horizontal"}),
    ] {
        assert!(chart(invalid).validate().is_err());
    }
}

#[test]
fn chart_label_limits_and_existing_permissive_options_do_not_change() {
    // This move does not tighten existing validation: empty axes, empty color,
    // blank facets, vertical orientation on any kind and overflow=false remain accepted.
    let mut bar =
        chart(json!({"type":"bar","x":"","y":"","overflow":false,"orientation":"horizontal"}));
    bar.tooltip = Some(vec!["field".into(); 32]);
    bar.x_title = Some("é".repeat(256));
    bar.y_title = Some("é".repeat(256));
    bar.validate().unwrap();
    bar.tooltip.as_mut().unwrap().push("extra".into());
    assert!(bar.validate().is_err());
    bar.tooltip = None;
    for field in ["x_title", "y_title"] {
        let mut encoded = serde_json::to_value(&bar).unwrap();
        encoded[field] = json!("é".repeat(257));
        assert!(chart(encoded).validate().is_err());
    }
    chart(json!({"type":"scatter","x":"x","y":"y","facet":" ","orientation":"vertical"}))
        .validate()
        .unwrap();
    chart(json!({"type":"scatter","x":"x","y":"y","color":"","layout":"regions"}))
        .validate()
        .unwrap();
}
