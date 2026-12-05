use super::*;

#[test]
fn index_rejects_removed_local_rebuild_options() {
    for key in [
        "rebuild_local_gold",
        "rebuild_local_views",
        "local",
        "shared",
    ] {
        let error = serde_json::from_value::<Index>(json!({key: true}))
            .err()
            .expect("removed index field must be rejected");
        assert!(
            error.to_string().contains("unknown field"),
            "{key}: {error}"
        );
    }
    let request: Index = serde_json::from_value(json!({"full": true})).unwrap();
    assert!(request.full);
}
