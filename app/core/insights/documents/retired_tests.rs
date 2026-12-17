use super::ReportSection;

#[test]
fn report_question_discards_retired_execution_fields() {
    let mut stored = serde_json::json!({
        "type": "question", "id": "storage",
        "question": "Which storage choices did we discuss?",
        "period": "all_history", "enabled": false, "width": "wide",
        "plan": {"steps": [{"method": "retired"}]},
        "planned_at": "2026-12-01T00:00:00Z"
    });
    let section: ReportSection = serde_json::from_value(stored.clone()).unwrap();
    let fields = stored.as_object_mut().unwrap();
    fields.remove("plan");
    fields.remove("planned_at");
    assert_eq!(serde_json::to_value(section).unwrap(), stored);
    stored["unexpected"] = serde_json::json!(true);
    assert!(serde_json::from_value::<ReportSection>(stored).is_err());
}
