use super::{add_weight, category, facet_category, integer_cmp_float};
use crate::analytics::{Column, Scalar};
use crate::insights::Chart;
use serde_json::json;
use std::cmp::Ordering;

#[test]
fn chart_histogram_compares_integer_observations_without_rounding() {
    for (integer, number, expected) in [
        (
            9_007_199_254_740_993,
            9_007_199_254_740_992.0,
            Ordering::Greater,
        ),
        (i64::MAX, 9_223_372_036_854_775_808.0, Ordering::Less),
        (i64::MIN, -9_223_372_036_854_775_808.0, Ordering::Equal),
        (
            i64::MIN + 1,
            -9_223_372_036_854_775_808.0,
            Ordering::Greater,
        ),
        (i64::MAX, -9_223_372_036_854_775_808.0, Ordering::Greater),
        (i64::MIN, 9_223_372_036_854_775_808.0, Ordering::Less),
        (i64::MIN, -9_223_372_036_854_777_856.0, Ordering::Greater),
        (0, 0.5, Ordering::Less),
        (0, -0.5, Ordering::Greater),
        (-1, -1.5, Ordering::Greater),
        (-1, -0.5, Ordering::Less),
    ] {
        assert_eq!(integer_cmp_float(integer, number), expected);
    }
    let columns = [Column {
        name: "x".into(),
        kind: "BIGINT".into(),
    }];
    let chart: Chart = serde_json::from_value(
        json!({"type":"histogram","x":"x","bins":[0,9_007_199_254_740_992.0]}),
    )
    .unwrap();
    chart
        .validate_rows(&columns, &[vec![Scalar::Integer(9_007_199_254_740_992)]])
        .unwrap();
    assert!(
        chart
            .validate_rows(&columns, &[vec![Scalar::Integer(9_007_199_254_740_993)]])
            .is_err()
    );
    let negative: Chart =
        serde_json::from_value(json!({"type":"histogram","x":"x","bins":[-1.5,-0.5]})).unwrap();
    negative
        .validate_rows(&columns, &[vec![Scalar::Integer(-1)]])
        .unwrap();
    assert!(
        negative
            .validate_rows(&columns, &[vec![Scalar::Integer(0)]])
            .is_err()
    );
}

#[test]
fn chart_groups_keep_typed_json_and_signed_zero_identity() {
    let distinct = [
        Scalar::Null,
        Scalar::Boolean(true),
        Scalar::Integer(1),
        Scalar::Number(1.0),
        Scalar::Text("1".into()),
        Scalar::Number(0.0),
        Scalar::Number(-0.0),
    ];
    for (index, left) in distinct.iter().enumerate() {
        for right in &distinct[index + 1..] {
            assert!(category(left) != category(right));
        }
    }
    assert!(category(&Scalar::Number(f64::NAN)) == category(&Scalar::Null));
    assert!(category(&Scalar::Number(f64::INFINITY)) == category(&Scalar::Null));
}

#[test]
fn chart_facets_follow_python_numeric_equality_without_integer_rounding() {
    for group in [
        vec![
            Scalar::Boolean(true),
            Scalar::Integer(1),
            Scalar::Number(1.0),
        ],
        vec![
            Scalar::Boolean(false),
            Scalar::Integer(0),
            Scalar::Number(-0.0),
            Scalar::Number(0.0),
        ],
        vec![
            Scalar::Integer(i64::MIN),
            Scalar::Number(-9_223_372_036_854_775_808.0),
        ],
    ] {
        for value in &group {
            assert!(facet_category(value).unwrap() == facet_category(&group[0]).unwrap());
        }
    }
    for (integer, number) in [
        (9_007_199_254_740_993, 9_007_199_254_740_992.0),
        (i64::MAX, 9_223_372_036_854_775_808.0),
    ] {
        assert!(
            facet_category(&Scalar::Integer(integer)).unwrap()
                != facet_category(&Scalar::Number(number)).unwrap()
        );
    }
    assert!(facet_category(&Scalar::Number(f64::NAN)).is_err());
}

#[test]
fn chart_pie_partial_sums_match_python_fsum_at_finite_overflow_boundary() {
    // Independent CPython 3.12.13 oracle: fsum([f64::MAX / 11] * 11)
    // is f64::MAX, although sum of the same observations overflows.
    let weights = vec![1.634_266_486_238_468_8e307; 11];
    assert!(weights.iter().sum::<f64>().is_infinite());
    let mut partials = Vec::new();
    for weight in weights {
        add_weight(&mut partials, weight).unwrap();
    }
    assert_eq!(
        partials.iter().rev().sum::<f64>().to_bits(),
        f64::MAX.to_bits()
    );
    let mut partials = Vec::new();
    add_weight(&mut partials, 1e308).unwrap();
    assert!(add_weight(&mut partials, 1e308).is_err());
}

#[test]
fn chart_special_presentations_refuse_reserved_columns_even_when_unused() {
    let columns = [
        Column {
            name: "x".into(),
            kind: "DOUBLE".into(),
        },
        Column {
            name: "y".into(),
            kind: "DOUBLE".into(),
        },
        Column {
            name: "group".into(),
            kind: "VARCHAR".into(),
        },
        Column {
            name: "__mash_color".into(),
            kind: "VARCHAR".into(),
        },
    ];
    let rows = vec![vec![
        Scalar::Integer(1),
        Scalar::Integer(1),
        Scalar::Text("term".into()),
        Scalar::Null,
    ]];
    for value in [
        json!({"type":"pie","x":"group","y":"y"}),
        json!({"type":"donut","x":"group","y":"y"}),
        json!({"type":"histogram","x":"x","bins":[0,2]}),
        json!({"type":"scatter","x":"x","y":"y","color":"group","layout":"regions"}),
        json!({"type":"wordcloud","x":"group","y":"y"}),
    ] {
        let chart: Chart = serde_json::from_value(value).unwrap();
        assert!(
            chart
                .validate_rows(&columns, &rows)
                .unwrap_err()
                .error
                .message
                .contains("__mash_")
        );
    }
}
