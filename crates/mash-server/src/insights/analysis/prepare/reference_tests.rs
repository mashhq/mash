use super::*;
use serde_json::json;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

fn fixture() -> Dataset {
    let value: serde_json::Value =
        serde_json::from_str(include_str!("stage_goldens.json")).unwrap();
    let mut data: Dataset = serde_json::from_value(value["cases"][0]["dataset"].clone()).unwrap();
    data.memories.push(serde_json::from_value(json!({"source_id":"laptop","id":"r1","kind":"preference","scope":"mash","revision":1,"body":"Synthetic preference","recorded_at":0})).unwrap());
    data.evidence.push(serde_json::from_value(json!({"source_id":"laptop","record_id":"r1","revision":1,"chat_id":"chat","message_id":"m0","quote":"Synthetic quote"})).unwrap());
    data.tool_calls.push(serde_json::from_value(json!({"source_id":"laptop","id":"tool","chat_id":"chat","turn_id":"t0","call_message_id":"m0","result_message_id":"m1","pairing_status":"paired","duration_status":"missing"})).unwrap());
    data
}

#[test]
fn insights_prepare_evidence_and_tool_references_are_source_scoped_and_revision_bound() {
    let base = fixture();
    let cancelled = AtomicBool::new(false);
    let control = Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: &cancelled,
        max_bytes: 512 * 1024 * 1024,
    };
    identity::validate(&base, &control).unwrap();
    let mutations: &[fn(&mut Dataset)] = &[
        |data| data.evidence[0].source_id = "server".to_owned(),
        |data| data.evidence[0].source_id = "missing".to_owned(),
        |data| data.evidence[0].revision = 99,
        |data| data.evidence[0].record_id = "missing".to_owned(),
        |data| data.evidence[0].message_id = "missing".to_owned(),
        |data| data.evidence[0].chat_id = "missing".to_owned(),
        |data| data.evidence[0].record_id.clear(),
        |data| data.memories.push(data.memories[0].clone()),
        |data| data.tool_calls[0].chat_id = "missing".to_owned(),
        |data| data.tool_calls[0].call_message_id = Some("missing".to_owned()),
        |data| {
            data.tool_calls[0].call_message_id = None;
            data.tool_calls[0].result_message_id = None;
        },
        |data| data.tool_calls[0].turn_id = Some(String::new()),
        |data| data.tool_calls[0].turn_id = Some("missing".to_owned()),
        |data| data.tool_calls[0].duration_message_id = Some("m3".to_owned()),
        |data| data.tool_calls.push(data.tool_calls[0].clone()),
        |data| {
            let mut other = data.chats[0].clone();
            other.id = "another".to_owned();
            data.chats.push(other);
            data.turns[0].chat_id = "another".to_owned();
        },
    ];
    for (index, mutation) in mutations.iter().enumerate() {
        let mut data = base.clone();
        mutation(&mut data);
        assert!(
            matches!(
                identity::validate(&data, &control),
                Err(Failure::InvalidDataset(_))
            ),
            "mutation{index}"
        );
    }
}
