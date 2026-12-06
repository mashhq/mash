#[test]
fn absent_membership_scope_is_unknown_rather_than_an_empty_report() {
    let unknown: crate::shared::Freshness =
        serde_json::from_str(r#"{"group_id":"group","nodes":[]}"#).unwrap();
    assert!(unknown.unpublished_nodes.is_none());
    let reported: crate::shared::Freshness =
        serde_json::from_str(r#"{"group_id":"group","nodes":[],"unpublished_nodes":[]}"#).unwrap();
    assert_eq!(reported.unpublished_nodes, Some(vec![]));
    assert!(
        !serde_json::to_string(&unknown)
            .unwrap()
            .contains("unpublished_nodes")
    );
}
