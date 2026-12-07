use super::*;
use serde_json::json;

#[test]
fn envelope_round_trips_opaque_inputs_and_absent_error_flags() {
    let encoded = r#"{"tool_calls":[{"name":"exec","call_id":"c1","input":{"cmd":["ls",null,3]}},{"name":"apply_patch","call_id":"c2","input":"*** Begin Patch"}],"tool_results":[{"call_id":"c1","is_error":true},{"call_id":"c2"}]}"#;
    let activity = Activity::decode(Some(encoded)).unwrap();
    assert_eq!(activity.tool_calls.len(), 2);
    assert_eq!(
        activity.tool_calls[0].input,
        Some(json!({"cmd": ["ls", null, 3]}))
    );
    assert_eq!(activity.tool_calls[1].input, Some(json!("*** Begin Patch")));
    assert_eq!(activity.tool_results[0].is_error, Some(true));
    assert_eq!(activity.tool_results[1].is_error, None);
    assert_eq!(activity.encode().unwrap().as_deref(), Some(encoded));
    activity.validate().unwrap();
    assert_eq!(Activity::default().encode().unwrap(), None);
    assert!(Activity::decode(None).unwrap().is_empty());
    assert!(Activity::decode(Some(r#"{"tool_calls":[],"future":1}"#)).is_err());
}

#[test]
fn validation_bounds_labels_and_redaction_keeps_inputs_structured() {
    assert!(
        Activity::call(Some("bad\nname"), None, None)
            .validate()
            .is_err()
    );
    assert!(Activity::call(Some(""), None, None).validate().is_err());
    let token = "ghp_0123456789abcdefghijklmnopqrstuvwxyzAB";
    let mut activity = Activity::call(
        Some("exec"),
        Some("c1"),
        Some(&json!({"env": {"TOKEN": token}, "args": [token, 1]})),
    );
    activity.redact();
    let input = activity.tool_calls[0].input.as_ref().unwrap();
    assert!(!input.to_string().contains(token), "{input}");
    assert!(input["env"]["TOKEN"].is_string());
    assert_eq!(input["args"][1], json!(1));
}

#[test]
fn model_attribution_and_execution_keep_unknowns_and_explicit_provenance() {
    let mut activity = Activity::call(Some("shell"), Some("call"), None);
    activity.model = Some(ModelAttribution {
        observed: Some("observed-v2".into()),
        requested: Some("auto".into()),
    });
    activity.tool_calls[0].execution = Some(Execution::provider(Some("completed".into()), Some(0)));
    activity.validate().unwrap();
    assert_eq!(
        Activity::decode(activity.encode().unwrap().as_deref()).unwrap(),
        activity
    );
    let execution = activity.tool_calls[0].execution.as_ref().unwrap();
    assert_eq!(execution.duration_source, Some(DurationSource::Provider));
    assert_eq!(execution.started_at_ms, None);
    assert_eq!(ModelAttribution::observed(Some("<synthetic>")), None);
    assert_eq!(ModelAttribution::observed(None), None);
    let unknown = Activity::decode(Some(
        r#"{"tool_calls":[{"execution":{"status":"future-state"}}]}"#,
    ))
    .unwrap();
    unknown.validate().unwrap();
    assert_eq!(
        unknown.tool_calls[0].execution.as_ref().unwrap().status,
        Some(ExecutionStatus::Other("future-state".into()))
    );
}

#[test]
fn execution_boundaries_are_validated_without_inventing_negative_durations() {
    let valid = Execution::boundaries(Some("completed".into()), Some(1_000), Some(1_025));
    assert_eq!(valid.duration_ms, Some(25));
    assert_eq!(
        valid.duration_source,
        Some(DurationSource::ExecutionBoundaries)
    );
    valid.validate().unwrap();
    let reversed = Execution::boundaries(None, Some(2_000), Some(1_000));
    assert_eq!(reversed.duration_ms, None);
    assert_eq!(reversed.completed_at_ms, Some(1_000));
    reversed.validate().unwrap();
    let mut invalid = valid;
    invalid.duration_ms = Some(999);
    assert!(invalid.validate().is_err());
    invalid.duration_source = None;
    assert!(invalid.validate().is_err());
    // Mash's own estimate is never a recorded execution measurement.
    let mut estimated = Execution::provider(None, Some(25));
    estimated.duration_source = Some(DurationSource::MessageBoundaries);
    assert!(estimated.validate().is_err());
}
