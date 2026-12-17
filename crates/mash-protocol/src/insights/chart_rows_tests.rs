use crate::analytics::{Column, Scalar};
use crate::insights::{Chart, ChartOrientation};
use serde_json::{Value, json};

fn chart(value: Value) -> Chart {
    serde_json::from_value(value).unwrap()
}
fn columns(pairs: &[(&str, &str)]) -> Vec<Column> {
    pairs
        .iter()
        .map(|(name, kind)| Column {
            name: (*name).into(),
            kind: (*kind).into(),
        })
        .collect()
}
fn rows(value: Value) -> Vec<Vec<Scalar>> {
    serde_json::from_value(value).unwrap()
}
fn invalid(chart: &Chart, columns: &[Column], rows: &[Vec<Scalar>]) {
    let error = chart.validate_rows(columns, rows).unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::Usage);
    assert!(!error.error.retryable);
}

#[test]
fn chart_rows_decimals_only_convert_used_fields_without_changing_rows() {
    for kind in ["NUMERIC", "DECIMAL(30, 20)"] {
        let cols = columns(&[("agent", "VARCHAR"), ("average", kind)]);
        let data = rows(json!([["codex", "821.1442786069651741"], ["other", null]]));
        let original = data.clone();
        chart(json!({"type":"bar","x":"agent","y":"average"}))
            .validate_rows(&cols, &data)
            .unwrap();
        assert_eq!(data, original);
        for kind in ["pie", "donut", "wordcloud"] {
            chart(json!({"type":kind,"x":"agent","y":"average"}))
                .validate_rows(&cols, &data[..1])
                .unwrap();
        }
        for value in ["oops", "", "NaN", "sNaN", "Infinity", "1e400", "1e-400"] {
            invalid(
                &chart(json!({"type":"bar","x":"agent","y":"average"})),
                &cols,
                &rows(json!([["codex", value]])),
            );
        }
    }
    let cols = columns(&[
        ("agent", "VARCHAR"),
        ("count", "BIGINT"),
        ("unused", "NUMERIC"),
    ]);
    let data = rows(json!([["codex", 4, "1e400"]]));
    chart(json!({"type":"bar","x":"agent","y":"count"}))
        .validate_rows(&cols, &data)
        .unwrap();
    invalid(
        &chart(json!({"type":"bar","x":"agent","y":"count","tooltip":["unused"]})),
        &cols,
        &data,
    );
    invalid(
        &chart(json!({"type":"bar","x":"agent","y":"count"})),
        &columns(&[("agent", "VARCHAR"), ("count", "DOUBLE")]),
        &rows(json!([["codex", "2.5"]])),
    );
}

#[test]
fn chart_rows_refuse_malformed_shape_missing_columns_and_input_bounds() {
    let mut hint = chart(json!({"type":"bar","x":"agent","y":"count"}));
    let cols = columns(&[("agent", "VARCHAR"), ("count", "BIGINT")]);
    let data = rows(json!([["codex", 1]]));
    hint.validate_rows(&cols, &data).unwrap();
    invalid(
        &chart(json!({"type":"bar","x":"missing","y":"count"})),
        &cols,
        &data,
    );
    invalid(&hint, &cols, &rows(json!([["codex"]])));
    invalid(&hint, &cols, &rows(json!([["codex", 1, 2]])));
    invalid(
        &hint,
        &columns(&[
            ("agent", "VARCHAR"),
            ("count", "BIGINT"),
            ("count", "BIGINT"),
        ]),
        &rows(json!([["codex", 1, 2]])),
    );
    invalid(&hint, &[], &[]);
    hint.color = Some("missing".into());
    invalid(&hint, &cols, &data);
    hint.color = None;
    hint.tooltip = Some(vec!["missing".into()]);
    invalid(&hint, &cols, &data);
    hint.tooltip = None;
    hint.title = Some("界".repeat(1000));
    hint.color_domain = Some(vec!["a".into(); 100]);
    hint.validate_rows(&cols, &data).unwrap();
    hint.title = Some("界".repeat(1001));
    invalid(&hint, &cols, &data);
    hint.title = None;
    hint.color_domain.as_mut().unwrap().push("extra".into());
    invalid(&hint, &cols, &data);
    hint.color_domain = None;
    hint.x = String::new();
    invalid(&hint, &cols, &data);
    hint.x = "界".repeat(257);
    invalid(&hint, &cols, &data);
    invalid(
        &chart(json!({"type":"line","x":"count","y":"agent"})),
        &cols,
        &data,
    );
}

#[test]
fn chart_rows_histograms_preserve_raw_observations_nulls_overflow_and_groups() {
    let cols = columns(&[("x", "DOUBLE"), ("group", "VARCHAR")]);
    let mut hint = chart(json!({"type":"histogram","x":"x","bins":[0,5]}));
    for data in [
        rows(json!([])),
        rows(json!([[null, "a"]])),
        rows(json!([[-1, "a"]])),
        rows(json!([[6, "a"]])),
        rows(json!([[true, "a"]])),
    ] {
        invalid(&hint, &cols, &data);
    }
    for number in [f64::INFINITY, f64::NAN] {
        invalid(&hint, &cols, &[vec![Scalar::Number(number), Scalar::Null]]);
    }
    hint.validate_rows(&cols, &rows(json!([[0, "a"], [5, "b"], [null, "c"]])))
        .unwrap();
    hint.overflow = Some(true);
    hint.validate_rows(&cols, &rows(json!([[-1, "a"], [null, "a"], [9, "b"]])))
        .unwrap();
    hint.color = Some("group".into());
    let data: Vec<_> = (0..100)
        .map(|i| vec![Scalar::Null, Scalar::Integer(i)])
        .chain([vec![Scalar::Integer(1), Scalar::Integer(0)]])
        .collect();
    hint.validate_rows(&cols, &data).unwrap();
    let mut extra = data;
    extra.push(vec![Scalar::Null, Scalar::Text("extra".into())]);
    invalid(&hint, &cols, &extra);
    for options in [
        json!({}),
        json!({"bins":[5,0]}),
        json!({"bins":[0,0]}),
        json!({"bins":[0,5],"y":"x"}),
        json!({"bins":[0,5],"tooltip":["group"]}),
        json!({"bins":[0,5],"orientation":"horizontal"}),
    ] {
        let mut value = json!({"type":"histogram","x":"x"});
        value
            .as_object_mut()
            .unwrap()
            .extend(options.as_object().unwrap().clone());
        invalid(&chart(value), &cols, &rows(json!([[1, "a"]])));
    }
}

#[test]
fn chart_rows_pie_and_donut_preserve_weight_and_typed_category_rules() {
    let cols = columns(&[("x", "VARCHAR"), ("y", "DOUBLE")]);
    for kind in ["pie", "donut"] {
        let mut hint = chart(json!({"type":kind,"x":"x","y":"y"}));
        for data in [
            rows(json!([])),
            rows(json!([["a", null]])),
            rows(json!([["a", -1]])),
            rows(json!([["a", 0]])),
            rows(json!([["a", 1], ["a", 2]])),
            rows(json!([["a", 1e308], ["b", 1e308]])),
        ] {
            invalid(&hint, &cols, &data);
        }
        invalid(
            &hint,
            &cols,
            &[vec![Scalar::Null, Scalar::Number(f64::INFINITY)]],
        );
        let data = vec![
            vec![Scalar::Integer(1), Scalar::Number(1.0)],
            vec![Scalar::Number(1.0), Scalar::Integer(1)],
            vec![Scalar::Boolean(true), Scalar::Integer(1)],
            vec![Scalar::Null, Scalar::Integer(1)],
            vec![Scalar::Text("1".into()), Scalar::Integer(1)],
            vec![Scalar::Number(0.0), Scalar::Integer(1)],
            vec![Scalar::Number(-0.0), Scalar::Integer(0)],
        ];
        hint.validate_rows(&cols, &data).unwrap();
        hint.color = Some("y".into());
        invalid(&hint, &cols, &data);
        hint.color = Some("x".into());
        hint.validate_rows(&cols, &data).unwrap();
        let many: Vec<_> = (0..101)
            .map(|i| vec![Scalar::Integer(i), Scalar::Integer(1)])
            .collect();
        invalid(&hint, &cols, &many);
    }
    // Decimal categories use renderer identity, while exact strings remain intact.
    invalid(
        &chart(json!({"type":"pie","x":"x","y":"y"})),
        &columns(&[("x", "NUMERIC"), ("y", "BIGINT")]),
        &rows(json!([["1.0", 1], ["1.00", 2]])),
    );
}

#[test]
fn chart_rows_wordcloud_weights_text_and_reserved_bounds() {
    let hint = chart(json!({"type":"wordcloud","x":"x","y":"y"}));
    let cols = columns(&[("x", "VARCHAR"), ("y", "DOUBLE")]);
    for value in [
        Scalar::Integer(0),
        Scalar::Integer(-1),
        Scalar::Number(f64::NAN),
        Scalar::Number(f64::INFINITY),
        Scalar::Boolean(true),
        Scalar::Text("large".into()),
        Scalar::Null,
    ] {
        let error = hint
            .validate_rows(&cols, &[vec![Scalar::Text("term".into()), value]])
            .unwrap_err();
        assert!(error.error.message.contains("positive finite"));
    }
    for text in ["", " \t", "\u{1c}"] {
        invalid(&hint, &cols, &rows(json!([[text, 1]])));
    }
    invalid(&hint, &cols, &rows(json!([[1, 1]])));
    let data: Vec<_> = (0..26)
        .map(|i| vec![Scalar::Text(format!("term{i}")), Scalar::Integer(1)])
        .collect();
    hint.validate_rows(&cols, &data[..25]).unwrap();
    invalid(&hint, &cols, &data);
    invalid(
        &hint,
        &columns(&[
            ("x", "VARCHAR"),
            ("y", "DOUBLE"),
            ("__mash_color", "VARCHAR"),
        ]),
        &rows(json!([["term", 1, "white"]])),
    );
}

#[test]
fn chart_rows_regions_facets_and_large_integer_equality_are_distinct() {
    let cols = columns(&[("x", "DOUBLE"), ("y", "DOUBLE"), ("group", "VARCHAR")]);
    let regions =
        chart(json!({"type":"scatter","x":"x","y":"y","color":"group","layout":"regions"}));
    let mut data: Vec<_> = (0..50)
        .map(|i| vec![Scalar::Integer(i), Scalar::Integer(0), Scalar::Integer(i)])
        .collect();
    data.push(vec![
        Scalar::Integer(0),
        Scalar::Integer(0),
        Scalar::Boolean(true),
    ]);
    data.push(vec![
        Scalar::Integer(0),
        Scalar::Integer(0),
        Scalar::Number(1.0),
    ]);
    invalid(&regions, &cols, &data);
    let facet = chart(json!({"type":"scatter","x":"x","y":"y","facet":"group"}));
    facet.validate_rows(&cols, &data).unwrap();
    for group in [
        Scalar::Integer(9_007_199_254_740_993),
        Scalar::Number(9_007_199_254_740_992.0),
    ] {
        data.push(vec![Scalar::Integer(0), Scalar::Integer(0), group]);
    }
    invalid(&facet, &cols, &data); // 52 facets; rounding the i64 first would hide one.
    regions.validate_rows(&cols, &data[..2]).unwrap();
    let mut bad = data[..2].to_vec();
    bad[0][0] = Scalar::Null;
    invalid(&regions, &cols, &bad);
    let large = vec![rows(json!([[0, 0, "a"]]))[0].clone(); 10_001];
    regions.validate_rows(&cols, &large[..10_000]).unwrap();
    invalid(&regions, &cols, &large);
    let many: Vec<_> = (0..52)
        .map(|i| vec![Scalar::Integer(i), Scalar::Integer(i), Scalar::Integer(i)])
        .collect();
    invalid(&facet, &cols, &many);
}

#[test]
fn chart_rows_all_kinds_axes_temporal_and_reserved_names() {
    let cols = columns(&[("x", "VARCHAR"), ("y", "BIGINT")]);
    let data = rows(json!([["a", 1]]));
    for kind in [
        "bar",
        "line",
        "stacked_bar",
        "stacked_area",
        "pie",
        "donut",
        "wordcloud",
    ] {
        chart(json!({"type":kind,"x":"x","y":"y"}))
            .validate_rows(&cols, &data)
            .unwrap();
    }
    let mut bar = chart(json!({"type":"bar","x":"y","y":"x","orientation":"horizontal"}));
    bar.validate_rows(&cols, &data).unwrap();
    bar.x = "x".into();
    invalid(&bar, &cols, &data);
    bar.x = "y".into();
    bar.y = Some("y".into());
    invalid(&bar, &cols, &data);
    let heatmap = chart(json!({"type":"heatmap","x":"x","y":"x","color":"y"}));
    heatmap.validate_rows(&cols, &data).unwrap();
    invalid(
        &chart(json!({"type":"heatmap","x":"x","y":"x"})),
        &cols,
        &data,
    );
    invalid(
        &chart(json!({"type":"heatmap","x":"x","y":"x","color":"x"})),
        &cols,
        &data,
    );
    let range = chart(json!({"type":"range_bar","x":"start","y":"row","x_end":"end"}));
    let temporal = columns(&[
        ("start", "TIMESTAMPTZ"),
        ("row", "VARCHAR"),
        ("end", "DATE"),
    ]);
    let events = rows(json!([["2026-01-01", "a", "2026-01-02"]]));
    range.validate_rows(&temporal, &events).unwrap();
    let mut bad = temporal.clone();
    bad[0].kind = "VARCHAR".into();
    invalid(&range, &bad, &events);
    bad = temporal;
    bad[1].kind = "DATE".into();
    invalid(&range, &bad, &events);
    invalid(
        &chart(json!({"type":"scatter","x":"x","y":"y"})),
        &cols,
        &data,
    );
    for kind in ["bar", "pie", "donut", "histogram", "wordcloud"] {
        let hint = if kind == "histogram" {
            chart(json!({"type":kind,"x":"y","bins":[0,2]}))
        } else {
            chart(json!({"type":kind,"x":"x","y":"y"}))
        };
        invalid(
            &hint,
            &columns(&[("x", "VARCHAR"), ("y", "BIGINT"), ("__mash_row", "BIGINT")]),
            &rows(json!([["a", 1, 0]])),
        );
    }
    let mut orientation = chart(json!({"type":"line","x":"x","y":"y"}));
    orientation.orientation = Some(ChartOrientation::Horizontal);
    invalid(&orientation, &cols, &data);
}
