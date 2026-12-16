use super::{history, metadata, outcome, proto, store, wire};
use crate::tools::{DurationSource, ModelAttribution};
use prost::Message;

#[test]
fn antigravity_metadata_preserves_model_names_and_namespaced_enum_ids() {
    let mut value = proto::StepMetadata {
        generator_model: 123,
        requested_model: Some(proto::ModelOrAlias {
            choice: Some(proto::ModelChoice::Alias(4)),
        }),
        ..Default::default()
    };
    assert_eq!(
        metadata::model(Some(&value)),
        Some(ModelAttribution {
            observed: Some("antigravity:model:123".into()),
            requested: Some("antigravity:alias:4".into())
        })
    );
    value.model_info = Some(proto::ModelInfo {
        model_name: "provider-model".into(),
        chat_model_name: String::new(),
    });
    assert_eq!(
        metadata::model(Some(&value)).unwrap().observed.as_deref(),
        Some("provider-model")
    );
    assert_eq!(metadata::model(Some(&proto::StepMetadata::default())), None);
}

#[test]
fn antigravity_metadata_native_tool_boundaries_survive_wire_and_normalization() {
    let metadata = proto::StepMetadata {
        created_at: Some(proto::Timestamp {
            seconds: 1,
            nanos: 0,
        }),
        started_at: Some(proto::Timestamp {
            seconds: 2,
            nanos: 100_000_000,
        }),
        completed_at: Some(proto::Timestamp {
            seconds: 2,
            nanos: 125_000_000,
        }),
        tool_call: Some(proto::ToolCall {
            id: "call".into(),
            name: "shell".into(),
            arguments_json: String::new(),
        }),
        ..Default::default()
    };
    let step = proto::Step {
        kind: proto::Kind::Generic as i32,
        status: proto::Status::Done as i32,
        metadata: Some(metadata.clone()),
        ..Default::default()
    };
    let bytes = step.encode_to_vec();
    let step = wire::step(&bytes, Some(&metadata.encode_to_vec()), &mut 4096).unwrap();
    let root = store::Root {
        trajectory: "t".into(),
        cascade: "c".into(),
        kind: 4,
        source: 1,
    };
    let outcome = outcome::Outcome {
        text: "done".into(),
        failed: false,
    };
    let rows =
        history::normalize(&root, &proto::Metadata::default(), 0, &step, Some(&outcome)).unwrap();
    let timing = rows[0].tools.tool_results[0].execution.as_ref().unwrap();
    assert_eq!(rows[0].created_at, Some(1000));
    assert_eq!(timing.duration_ms, Some(25));
    assert_eq!(timing.started_at_ms, Some(2100));
    assert_eq!(
        timing.duration_source,
        Some(DurationSource::ExecutionBoundaries)
    );
}
