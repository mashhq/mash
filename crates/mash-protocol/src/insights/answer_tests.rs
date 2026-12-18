use super::*;
use mash_model::ErrorKind;

fn failure(code: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "ok": false, "error": {"code": code, "message": "bounded explanation"}
    }))
    .unwrap()
}

#[test]
fn insights_answer_preserves_prepare_source_change_without_index_repair() {
    let error = answer::<bool>(&failure("source_changed"), None).unwrap_err();
    assert_eq!(error.error.kind, ErrorKind::SourceChanged);
    assert_eq!(error.error.message, "bounded explanation");
    assert!(!error.error.retryable);
    assert!(error.error.recommended_action.is_none());
}

#[test]
fn insights_answer_uses_actual_limit_for_both_deadline_codes() {
    let limit = Duration::from_millis(1234);
    for code in ["deadline", "analysis_timeout"] {
        let error = answer::<bool>(&failure(code), Some(limit)).unwrap_err();
        let expected = AppError::query_timeout(limit);
        assert_eq!(error.error.kind, ErrorKind::QueryTimeout);
        assert_eq!(error.error.message, expected.error.message);
        let without_limit = answer::<bool>(&failure(code), None).unwrap_err();
        assert_eq!(without_limit.error.kind, ErrorKind::Usage);
    }
    let other = answer::<bool>(&failure("invalid_options"), Some(limit)).unwrap_err();
    assert_eq!(other.error.kind, ErrorKind::Usage);
    assert_eq!(
        other.error.message,
        "Mash Insights invalid_options: bounded explanation"
    );
    let invalid = answer::<bool>(br#"{"ok":false,"result":true}"#, Some(limit)).unwrap_err();
    assert_eq!(
        invalid.error.message,
        "Mash Insights returned an invalid success marker"
    );
}
