use super::*;
use crate::{role::Role, tools::DurationSource};
use serde_json::json;

#[test]
fn copilot_ide_metadata_survives_snapshot_and_result_mutations() {
    let request = json!({"requestId":"r", "message":"Question", "timestamp":1000,
        "modelId":"requested-model", "response":[{"kind":"markdownContent","content":{"value":"Answer"}}]});
    let initial = json!({"version":3,"sessionId":"s","creationDate":1000,"requests":[request]});
    let file = tempfile::NamedTempFile::new().unwrap();
    let operations = [
        json!({"kind":0,"v":initial}),
        json!({"kind":1,"k":["requests",0,"result"],"v":{"metadata":{"resolvedModel":"actual-model"}}}),
    ];
    std::fs::write(
        file.path(),
        operations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
    .unwrap();
    let mut unreadable = crate::copilot::Unreadable::default();
    let snapshot = super::super::replay::read(file.path(), &mut unreadable).unwrap();
    let messages = super::super::normalize("s", snapshot.requests).unwrap();
    let rows = messages
        .into_rows()
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    assert_eq!(rows[0].role, Role::User);
    assert_eq!(
        rows[0].tools.model,
        ModelAttribution::requested(Some("requested-model"))
    );
    assert_eq!(
        rows[1].tools.model,
        Some(ModelAttribution {
            observed: Some("actual-model".into()),
            requested: Some("requested-model".into())
        })
    );
    let request = serde_json::from_value(
        json!({"requestId":"r2","message":"Other","modelId":"requested-only"}),
    )
    .unwrap();
    assert_eq!(
        attribution(&request),
        ModelAttribution::requested(Some("requested-only"))
    );
}

#[test]
fn copilot_ide_metadata_uses_explicit_tool_durations_only() {
    let terminal = execution(Some(
        &json!({"kind":"terminal", "terminalCommandState":{"duration":0,"exitCode":0}}),
    ))
    .unwrap();
    assert_eq!(terminal.duration_ms, Some(0));
    assert_eq!(terminal.duration_source, Some(DurationSource::Provider));
    assert_eq!(terminal.started_at_ms, None);
    assert_eq!(terminal.status.unwrap().as_str(), "completed");
    assert_eq!(
        execution(Some(
            &json!({"kind":"terminal","terminalCommandState":{"duration":-1}})
        )),
        None
    );
    assert_eq!(
        execution(Some(&json!({"kind":"input","duration":123}))),
        None
    );
    let request = serde_json::from_value(json!({"requestId":"r","message":"Run", "timestamp":1000,
        "response":[{"kind":"toolInvocationSerialized","toolId":"terminal","toolCallId":"call",
          "toolSpecificData":{"kind":"terminal","terminalCommandState":{"duration":25,"exitCode":1}},
          "resultDetails":{"isError":true}}]})).unwrap();
    let rows = super::super::normalize("s", vec![request])
        .unwrap()
        .into_rows()
        .unwrap()
        .map(Result::unwrap)
        .collect::<Vec<_>>();
    assert_eq!(
        rows[1].tools.tool_calls[0]
            .execution
            .as_ref()
            .unwrap()
            .duration_ms,
        Some(25)
    );
    assert_eq!(
        rows[2].tools.tool_results[0]
            .execution
            .as_ref()
            .unwrap()
            .duration_ms,
        Some(25)
    );
}
