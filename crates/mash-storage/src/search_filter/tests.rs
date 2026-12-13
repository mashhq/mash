use super::*;

#[test]
fn diagnostic_fields_are_deduplicated_across_boolean_and_shorthand_filters() {
    let selection: Selection = serde_json::from_str(
        r#"{
        "provider":["codex"], "days":0,
        "filter":{"all":[{"provider":[]},{"any":[{"role":["user"]},
            {"not":{"project":["private-filter-canary"]}}]},{"after":1}]}
    }"#,
    )
    .unwrap();
    assert_eq!(
        selection.fields(),
        [Field::Provider, Field::Role, Field::Project, Field::After]
    );
    assert!(
        !serde_json::to_string(&selection.fields())
            .unwrap()
            .contains("private-filter-canary")
    );
    assert_eq!(Selection::default().fields(), [] as [Field; 0]);
}

#[test]
fn expressions_validate_and_compile_without_interpolating_query_syntax() {
    let f: Filter = serde_json::from_str(r#"{"all":[{"any":[{"provider":["codex"]},{"role":["user"]}]},{"not":{"project":["x') OR TRUE --"]}},{"after":1}]}"#).unwrap();
    f.validate().unwrap();
    assert!(f.sql(Some("local")).contains("'x'') OR TRUE --'"));
    assert_eq!(
        Filter::Node(vec!["local".into()]).sql(Some("local")),
        "COALESCE('local' IN ('local'), FALSE)"
    );
    assert_eq!(timestamp("2026-09-30").unwrap(), 1_790_726_400);
    // A timestamp keeps its own offset; a bare date is midnight UTC.
    assert_eq!(timestamp("2026-09-30T00:00:00Z").unwrap(), 1_790_726_400);
    assert_eq!(
        timestamp("2026-09-30T02:00:00.75+02:00").unwrap(),
        1_790_726_400
    );
    assert!(timestamp("2026-09-30T00:00:00").is_err());
    assert!(timestamp("yesterday").is_err());
    assert!(serde_json::from_str::<Filter>(r#"{"provider":["invalid"]}"#).is_err());
    assert!(Filter::Project(vec!["nul\0".into()]).validate().is_err());
    let mut deep = Filter::All(vec![]);
    for _ in 0..10 {
        deep = Filter::Not(Box::new(deep));
    }
    assert!(deep.validate().is_err());
    assert!(serde_json::from_str::<Filter>(r#"{"project":["x"],"role":["user"]}"#).is_err());
}

#[test]
fn only_node_predicates_rule_a_node_out() {
    let filter = |json: &str| serde_json::from_str::<Filter>(json).unwrap();
    let only_a = filter(r#"{"node":["a"]}"#);
    assert!(only_a.admits_node("a"));
    assert!(!only_a.admits_node("b"));
    assert!(!filter(r#"{"node":[]}"#).admits_node("a"));
    assert!(!filter(r#"{"not":{"node":["a"]}}"#).admits_node("a"));
    assert!(filter(r#"{"not":{"node":["a"]}}"#).admits_node("b"));
    // Another predicate might hold for some of b's messages.
    let either = filter(r#"{"any":[{"node":["a"]},{"project":["p"]}]}"#);
    assert!(either.admits_node("b"));
    assert!(!filter(r#"{"all":[{"node":["a"]},{"project":["p"]}]}"#).admits_node("b"));
    assert!(filter(r#"{"not":{"all":[{"node":["a"]},{"role":["user"]}]}}"#).admits_node("a"));
    assert!(!filter(r#"{"any":[]}"#).admits_node("a"));
    assert!(filter(r#"{"all":[]}"#).admits_node("a"));
    assert!(filter(r#"{"provider":["codex"]}"#).admits_node("a"));
    let resolved = Selection {
        node: vec!["a".into()],
        ..Selection::default()
    }
    .resolve("caller")
    .unwrap();
    assert!(!resolved.filter.admits_node("b"));
}

#[test]
fn a_list_selector_takes_one_value_or_several() {
    let one: Selection =
        serde_json::from_str(r#"{"project": "/work/app", "provider": "codex"}"#).unwrap();
    assert_eq!(one.project, ["/work/app"]);
    assert_eq!(one.provider.len(), 1);
    let many: Selection =
        serde_json::from_str(r#"{"project": ["/work/app", "/work/site"], "chat": []}"#).unwrap();
    assert_eq!(many.project.len(), 2);
    assert!(many.chat.is_empty() && many.node.is_empty());
    assert!(serde_json::from_str::<Selection>(r#"{"project": 7}"#).is_err());
}
