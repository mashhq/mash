use super::super::{Scalar, sql};
use super::*;
use proptest::prelude::*;
use std::collections::BTreeMap;

fn recipes() -> BTreeMap<String, Request> {
    serde_json::from_str(include_str!("recipes.json")).unwrap()
}

#[test]
fn analytics_builder_recipes_and_catalog_examples_pass_current_guard() {
    for (name, request) in recipes() {
        let inspection = compile(&request).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let checked = sql::check(
            &inspection.query.sql,
            &inspection
                .query
                .parameters
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert_eq!(
            checked.uses_tool_calls,
            name == "tools" || name == "tool_evidence"
        );
        if name == "tool_evidence" {
            assert_eq!(inspection.query.sql.matches("JOIN \"chats\"").count(), 1);
            assert!(inspection.query.sql.contains("INNER JOIN \"messages\""));
            assert!(!inspection.query.sql.contains("LEFT JOIN"));
            continue;
        }
        assert!(
            inspection
                .query
                .sql
                .contains("\"c\".\"source_id\" = \"r\".\"source_id\"")
        );
        assert!(
            inspection
                .query
                .sql
                .contains("\"c\".\"id\" = \"r\".\"chat_id\"")
        );
    }
    for example in catalog().examples {
        compile(&example.request).unwrap();
    }
}

#[test]
fn analytics_builder_all_catalog_measures_compile_and_preserve_units() {
    for definition in catalog().measures {
        let request = Request {
            measures: vec![Measure {
                name: definition.name.clone(),
                alias: None,
                filter: None,
            }],
            ..Request::default()
        };
        let result = compile(&request).unwrap();
        assert_eq!(result.grain, definition.grain);
        assert_eq!(result.measures[0].unit, definition.unit);
    }
}

#[test]
fn analytics_builder_all_generic_aggregates_and_qualified_distinct() {
    for op in catalog().aggregate_ops {
        let request = Request {
            grain: Some(Grain::Messages),
            aggregates: vec![Aggregate {
                op,
                field: Some("dialogue_characters".into()),
                alias: "value".into(),
                percentile: (op == AggregateOp::Percentile).then_some(0.95),
                filter: None,
            }],
            ..Request::default()
        };
        compile(&request).unwrap();
    }
    for field in ["chat_id", "message_id", "turn_id"] {
        let request = Request {
            grain: Some(Grain::Messages),
            aggregates: vec![Aggregate {
                op: AggregateOp::CountDistinct,
                field: Some(field.into()),
                alias: "unique_count".into(),
                percentile: None,
                filter: None,
            }],
            ..Request::default()
        };
        let sql = compile(&request).unwrap().query.sql;
        assert!(
            sql.contains("COUNT(DISTINCT (\"r\".\"source_id\","),
            "{sql}"
        );
    }
}

#[test]
fn analytics_builder_population_union_keeps_measure_filters_separate() {
    let request = Request {
        measures: vec![
            Measure {
                name: "prompts".into(),
                alias: None,
                filter: None,
            },
            Measure {
                name: "responses".into(),
                alias: None,
                filter: None,
            },
        ],
        group_by: vec![Dimension::Field("agent".into())],
        ..Request::default()
    };
    let query = compile(&request).unwrap().query;
    assert!(query.sql.contains(" OR "));
    assert_eq!(query.sql.matches("COUNT(*) FILTER").count(), 2);
    assert!(
        query
            .parameters
            .values()
            .any(|value| *value == Scalar::Text("user".into()))
    );
    assert!(
        query
            .parameters
            .values()
            .any(|value| *value == Scalar::Text("assistant".into()))
    );
}

#[test]
fn analytics_builder_session_bins_and_rows_preserve_types_and_order() {
    // The default idle time reads the sessions stored with each chat.
    let stored = compile(&recipes()["sessions"]).unwrap().query;
    assert!(stored.sql.contains("FROM \"sessions\""), "{}", stored.sql);
    assert!(!stored.sql.contains("ROWS UNBOUNDED PRECEDING"));
    let mut request = recipes()["sessions"].clone();
    request.session = Some(Session { idle_minutes: 45.0 });
    let query = compile(&request).unwrap().query;
    assert!(query.sql.contains("ROWS UNBOUNDED PRECEDING"));
    // Messages are ordered once, by time under integer keys: the three
    // functions over them share one window, and no text identity is sorted.
    assert_eq!(
        query
            .sql
            .matches(
                "OVER (PARTITION BY \"k\".\"chat_key\", \"s\".\"source_key\" ORDER BY \"m\".\"created_at\" ASC)"
            )
            .count(),
        3
    );
    assert!(!query.sql.contains("PARTITION BY \"source_id\""));
    assert!(query.sql.contains("AS INTERVAL)"));
    assert!(query.sql.contains("AS INTEGER) AS \"bin_start\""));
    assert!(query.sql.contains("AS INTEGER) AS \"bin_end\""));
    assert!(
        query
            .parameters
            .values()
            .any(|value| *value == Scalar::Integer(60))
    );
    let mut request = recipes()["session_rows"].clone();
    request.session = Some(Session { idle_minutes: 0.5 });
    let query = compile(&request).unwrap().query;
    assert!(
        query
            .sql
            .contains("CAST(\"r\".\"elapsed_minutes\" AS DOUBLE PRECISION)")
    );
    assert!(
        query
            .parameters
            .values()
            .any(|value| *value == Scalar::Number(0.5))
    );
}

#[test]
fn analytics_builder_grouped_parameters_reuse_selected_ordinals() {
    for name in ["usage", "models", "tools", "sessions"] {
        let query = compile(&recipes()[name]).unwrap().query;
        assert!(query.sql.contains("GROUP BY 1"), "{name}");
    }
}

#[test]
fn analytics_builder_all_filters_are_typed_and_bound() {
    let values = [
        serde_json::json!({"op":"eq","field":"project","value":"x"}),
        serde_json::json!({"op":"ne","field":"project","value":null}),
        serde_json::json!({"op":"lt","field":"dialogue_characters","value":20}),
        serde_json::json!({"op":"lte","field":"dialogue_characters","value":20}),
        serde_json::json!({"op":"gt","field":"dialogue_characters","value":20}),
        serde_json::json!({"op":"gte","field":"dialogue_characters","value":20}),
        serde_json::json!({"op":"in","field":"project","values":["x","y"]}),
        serde_json::json!({"op":"not_in","field":"project","values":[]}),
        serde_json::json!({"op":"is_null","field":"model_id"}),
        serde_json::json!({"op":"is_not_null","field":"model_id"}),
        serde_json::json!({"op":"contains","field":"title","value":"%_'; $1","case_sensitive":false}),
        serde_json::json!({"op":"not","filter":{"op":"eq","field":"has_dialogue","value":false}}),
    ];
    for value in values {
        let mut request = recipes()["usage"].clone();
        request.filter = Some(serde_json::from_value(value).unwrap());
        let query = compile(&request).unwrap().query;
        assert!(!query.sql.contains("%_';"));
    }
}

#[test]
fn analytics_builder_time_buckets_include_explicit_zone() {
    for bucket in [TimeBucket::Day, TimeBucket::Week, TimeBucket::Month] {
        let mut request = recipes()["usage"].clone();
        request.group_by = vec![Dimension::Computed(ComputedDimension::Time {
            field: "created_at".into(),
            bucket,
            timezone: "Europe/Berlin".into(),
            alias: "period".into(),
        })];
        request.order_by.clear();
        let query = compile(&request).unwrap().query;
        assert!(query.sql.contains("timezone("));
        assert!(
            query
                .parameters
                .values()
                .any(|value| *value == Scalar::Text("Europe/Berlin".into()))
        );
    }
}

#[test]
fn analytics_builder_having_total_and_safe_ratio_compile_before_top_n() {
    let mut request = catalog().examples.pop().unwrap().request;
    request.having = Some(Filter::Gte {
        field: "prompts".into(),
        value: Scalar::Integer(2),
    });
    request.limit = Some(3);
    let query = compile(&request).unwrap().query;
    assert!(query.sql.contains("sum(\"prompts\") OVER ()"));
    assert!(query.sql.contains("nullif("));
    assert!(query.sql.contains("AS NUMERIC)"));
}

#[test]
fn analytics_builder_evidence_keeps_identity_eligibility_and_limit() {
    let query = compile(&recipes()["tool_evidence"]).unwrap().query;
    for field in ["source_id", "chat_id", "node_id", "units", "last_activity"] {
        assert!(query.sql.contains(field));
    }
    assert!(
        query
            .sql
            .contains("\"duration_message\".\"source_id\" = \"r\".\"source_id\"")
    );
    assert!(
        query
            .parameters
            .values()
            .any(|value| *value == Scalar::Text("measured".into()))
    );
    assert!(query.sql.contains("DESC NULLS LAST"));
}

#[test]
fn analytics_builder_rejects_mixed_grains_unknown_fields_and_limits() {
    let invalid = [
        serde_json::json!({"version":2,"measures":[{"name":"prompts"}]}),
        serde_json::json!({"version":1,"measures":[{"name":"prompts"},{"name":"turns"}]}),
        serde_json::json!({"version":1,"measures":[{"name":"prompts"}],"group_by":["content"]}),
        serde_json::json!({"version":1,"measures":[{"name":"prompts","alias":"x; drop"}]}),
        serde_json::json!({"version":1,"measures":[{"name":"prompts"}],"limit":0}),
        serde_json::json!({"version":1,"measures":[{"name":"prompts"}],"filter":{"op":"eq","field":"has_dialogue","value":"true"}}),
        serde_json::json!({"version":1,"grain":"messages","aggregates":[{"op":"mean","field":"model_id","alias":"mean"}]}),
        serde_json::json!({"version":1,"measures":[{"name":"sessions"}],"session":{"idle_minutes":0}}),
    ];
    for value in invalid {
        assert!(
            compile(&serde_json::from_value(value.clone()).unwrap()).is_err(),
            "accepted {value}"
        );
    }
}

#[test]
fn analytics_builder_exports_versioned_contract_when_requested() {
    let Ok(directory) = std::env::var("MASH_BUILDER_CONTRACT_DIR") else {
        return;
    };
    std::fs::create_dir_all(&directory).unwrap();
    let path = std::path::Path::new(&directory);
    for (name, value) in [
        (
            "request.schema.json",
            serde_json::to_value(schemars::schema_for!(Request)).unwrap(),
        ),
        (
            "inspection.schema.json",
            serde_json::to_value(schemars::schema_for!(Inspection)).unwrap(),
        ),
        (
            "catalog.schema.json",
            serde_json::to_value(schemars::schema_for!(Catalog)).unwrap(),
        ),
        ("catalog.json", serde_json::to_value(catalog()).unwrap()),
        ("recipes.json", serde_json::to_value(recipes()).unwrap()),
        (
            "compiled-recipes.json",
            serde_json::to_value(
                recipes()
                    .into_iter()
                    .map(|(name, request)| (name, compile(&request).unwrap()))
                    .collect::<BTreeMap<_, _>>(),
            )
            .unwrap(),
        ),
    ] {
        std::fs::write(path.join(name), serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn analytics_builder_hostile_values_remain_parameters(value in ".{0,80}") {
        let mut request = recipes()["responses"].clone();
        request.filter = Some(Filter::Eq { field: "project".into(), value: Scalar::Text(value.clone()) });
        let result = compile(&request).unwrap();
        prop_assert!(result.query.parameters.values().any(|parameter| *parameter == Scalar::Text(value.clone())));
    }
}
