//! Mistakes a caller can make, and what each answer tells them.
use super::super::Scalar;
use super::*;
use serde_json::json;

fn rejection(value: serde_json::Value) -> String {
    let error = compile(&serde_json::from_value(value).unwrap()).unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::Usage);
    error.error.message
}

fn bucketed(timezone: &str) -> serde_json::Value {
    json!({"version":1,"measures":[{"name":"prompts"}],"group_by":[
        {"kind":"time","field":"created_at","bucket":"day","timezone":timezone,"alias":"day"}
    ]})
}

#[test]
fn analytics_builder_unknown_time_zone_is_named_before_any_query() {
    for zone in ["Mars/Olympus", "Europe/Berlinn", "Etc/Unknown", "CEST"] {
        let message = rejection(bucketed(zone));
        assert!(
            message.starts_with(&format!("unknown time zone {zone:?}")),
            "{message}"
        );
    }
    for zone in [
        "UTC",
        "Europe/Berlin",
        "europe/berlin",
        "America/Argentina/Buenos_Aires",
        "Etc/GMT+3",
        "US/Pacific",
    ] {
        compile(&serde_json::from_value(bucketed(zone)).unwrap()).unwrap();
    }
    assert!(rejection(bucketed("UTC'; --")).contains("must name an IANA time zone"));
}

#[test]
fn analytics_builder_mixed_grains_name_each_grain_and_what_fits_together() {
    assert_eq!(
        rejection(json!({"version":1,"measures":[
            {"name":"prompts"},{"name":"turns"},{"name":"responses"},{"name":"timed_turns"}
        ]})),
        "measures of different grains cannot share one result: prompts, responses (messages grain); turns, timed_turns (turns grain). Request each group separately"
    );
    assert_eq!(
        rejection(json!({"version":1,"grain":"tool_calls","measures":[{"name":"prompts"}]})),
        "the request declares tool_calls grain, which does not fit its measures: prompts (messages grain). Omit grain, and request measures of different grains separately"
    );
    let field =
        rejection(json!({"version":1,"measures":[{"name":"prompts"}],"group_by":["tool_name"]}));
    assert!(
        field.starts_with(
            "field \"tool_name\" is unavailable at messages grain; available fields: "
        ),
        "{field}"
    );
    let value = rejection(json!({"version":1,"measures":[{"name":"prompts"}],
        "filter":{"op":"eq","field":"has_dialogue","value":"true"}}));
    assert_eq!(value, "filter value does not match the boolean field");
}

#[test]
fn analytics_builder_unreadable_requests_name_the_mistake_and_the_choices() {
    let unreadable = |value: serde_json::Value| {
        serde_json::from_value::<Request>(value)
            .unwrap_err()
            .to_string()
    };
    let key = unreadable(json!({"version":1,"measures":[{"name":"prompts"}],"colour":"red"}));
    assert!(
        key.contains("unknown field `colour`") && key.contains("`group_by`"),
        "{key}"
    );
    let operator = unreadable(json!({"version":1,"measures":[{"name":"prompts"}],
        "filter":{"op":"like","field":"agent","value":"c%"}}));
    assert!(operator.contains("unknown variant `like`"), "{operator}");
    for name in catalog().filter_ops {
        assert!(operator.contains(&format!("`{name}`")), "{operator}");
    }
    let bucket = unreadable(
        json!({"version":1,"measures":[{"name":"prompts"}],"group_by":[
            {"kind":"time","field":"created_at","bucket":"hour","timezone":"UTC","alias":"hour"}
        ]}),
    );
    assert!(
        bucket.contains("unknown variant `hour`") && bucket.contains("`week`"),
        "{bucket}"
    );
    let shape = unreadable(json!({"version":1,"measures":[{"name":"prompts"}],"group_by":[7]}));
    assert!(
        shape.contains("a dimension is a field name or an object"),
        "{shape}"
    );
}

#[test]
fn analytics_builder_limit_probe_reads_one_row_past_the_limit_only_when_it_can_show() {
    let request = |value| serde_json::from_value::<Request>(value).unwrap();
    let limited = request(
        json!({"version":1,"measures":[{"name":"prompts"}],"group_by":["agent"],
        "order_by":[{"field":"prompts","direction":"desc"}],"limit":5}),
    );
    let inspected = compile(&limited).unwrap().query;
    assert!(
        inspected.sql.ends_with("LIMIT $value_5"),
        "{}",
        inspected.sql
    );
    let limits = |query: &Query| {
        query
            .parameters
            .values()
            .filter(|value| matches!(value, Scalar::Integer(5 | 6)))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(limits(&inspected), [Scalar::Integer(5)]);
    let (written, probe) = compile_probing(&limited).unwrap();
    let probe = probe.unwrap();
    assert_eq!(probe.limit, 5);
    assert_eq!(probe.query.sql, inspected.sql);
    assert_eq!(limits(&written.query), [Scalar::Integer(5)]);
    assert_eq!(limits(&probe.query), [Scalar::Integer(6)]);
    assert!(limit_reached(5).message.contains("limit of 5"));

    // A row cap equal to the limit still shows whether a sixth row exists.
    let mut capped = limited.clone();
    capped.limits.max_rows = 5;
    assert!(compile_probing(&capped).unwrap().1.is_some());
    // A row cap below the limit decides alone and reports itself.
    capped.limits.max_rows = 4;
    assert!(compile_probing(&capped).unwrap().1.is_none());
    // Evidence has its own limit and uses the request's to choose groups.
    let mut evidence = limited;
    evidence.evidence = Some(Evidence {
        limit: 10,
        measures: Vec::new(),
    });
    assert!(compile_probing(&evidence).unwrap().1.is_none());
    // No recipe sets a limit, so each runs exactly the query it always has.
    for (name, recipe) in serde_json::from_str::<std::collections::BTreeMap<String, Request>>(
        include_str!("recipes.json"),
    )
    .unwrap()
    {
        assert!(compile_probing(&recipe).unwrap().1.is_none(), "{name}");
    }
}

#[test]
fn analytics_builder_catalog_explains_missing_values_and_limit() {
    let advice = catalog().advice;
    let message = |code: &str| {
        &advice
            .iter()
            .find(|advice| advice.code == code)
            .unwrap()
            .message
    };
    assert!(message("missing_values").contains("ne, not_in and not"));
    assert!(message("limit").contains("limit_reached"));
}
