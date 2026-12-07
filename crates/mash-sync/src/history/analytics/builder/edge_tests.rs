//! Mistakes a caller can make, and what each answer tells them.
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
fn analytics_builder_catalog_explains_missing_values() {
    let advice = catalog().advice;
    let message = |code: &str| {
        &advice
            .iter()
            .find(|advice| advice.code == code)
            .unwrap()
            .message
    };
    assert!(message("missing_values").contains("ne, not_in and not"));
}
