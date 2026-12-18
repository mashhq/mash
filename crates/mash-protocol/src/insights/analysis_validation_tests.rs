use super::*;

#[test]
fn analysis_source_mapping_preserves_explicit_empty_scope_and_projection() {
    let options: Options = serde_json::from_str(
        r#"{"action":"prepare","text":"dialogue","selection":{"chats":[],"sources":[],"agents":[],"start":"2026-12-01T01:00:00+01:00"},"controls":{"exclude_subagents":true}}"#,
    ).unwrap();
    validate(&options).unwrap();
    let selected = selection(&options).unwrap();
    assert_eq!(selected.start, Some(1_796_083_200_000));
    assert!(matches!(
        selected.text,
        Some(crate::analytics::Text::Dialogue)
    ));
    assert_eq!(selected.chats, Some(Vec::new()));
    assert_eq!(selected.sources, Some(Vec::new()));
    assert_eq!(selected.agents, Some(Vec::new()));
    assert!(selected.exclude_subagents);
    let restored = selected.scope().selection();
    assert!(restored.text.is_none());
    assert_eq!(restored.scope(), selected.scope());
    let absent: Options = serde_json::from_str(r#"{"action":"prepare"}"#).unwrap();
    let absent = selection(&absent).unwrap();
    assert!(absent.chats.is_none());
    assert!(absent.sources.is_none());
    assert!(absent.agents.is_none());
}

#[test]
fn analysis_shared_execution_validation_keeps_selection_and_limit_refusals() {
    for fields in [
        r#""limits":{"max_units":0}"#,
        r#""selection":{"turns":[]}"#,
        r#""selection":{"start":"2026-12-02T00:00:00Z","end":"2026-12-01T00:00:00Z"}"#,
        r#""selection":{"start":"2026-12-01T00:00:00"}"#,
        r#""topic_count":"auto""#,
    ] {
        let body = format!(r#"{{"action":"prepare",{fields}}}"#);
        let options: Options = serde_json::from_str(&body).unwrap();
        assert!(validate(&options).is_err(), "{body}");
    }
}
