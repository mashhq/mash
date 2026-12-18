use super::*;
mod legacy;
mod lifecycle;
mod query;
use serde_json::{Value, json};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        cancelled: signal,
        deadline: Instant::now() + Duration::from_secs(30),
        max_bytes: 256 * 1024 * 1024,
    }
}
fn now() -> jiff::Timestamp {
    "2025-03-30T12:00:00Z".parse().unwrap()
}
fn request(value: Value, work: &Work<'_>) -> Request {
    let bytes = serde_json::to_vec(&value).unwrap();
    drop(value);
    decode(&bytes, work).unwrap()
}
fn run(value: Value, root: &Path, work: &Work<'_>) -> Reports {
    match execute(request(value, work), root, now(), work).unwrap() {
        Outcome::Complete(value) => *value,
        Outcome::NeedsAnalysis(_) => panic!("unexpected fitting"),
    }
}
fn save(root: &Path, definition: Value, work: &Work<'_>) -> Saved {
    let payload = json!({"operation":"report","request":{"action":"save","definition":definition}});
    drop(definition);
    run(payload, root, work).reports.remove(0)
}
fn error(value: Result<Outcome>) -> Error {
    match value {
        Err(error) => error,
        Ok(_) => panic!("expected refusal"),
    }
}
fn id_action(saved: &Saved, action: &str) -> Value {
    if action == "get" {
        json!({"action":action,"id":saved.id})
    } else {
        json!({"action":action,"id":saved.id,"expected_revision":saved.revision})
    }
}
fn refresh(root: &Path, saved: &Saved, rows: Value, work: &Work<'_>) -> Value {
    let inspected = inspect(
        serde_json::from_value(id_action(saved, "refresh")).unwrap(),
        root,
        now(),
        work,
    )
    .unwrap();
    let query = inspected.resolved_query.unwrap();
    let payload = json!({"operation":"report", "request":id_action(saved,"refresh"), "resolved_revision":saved.revision, "resolved_query":query,
        "query_result":{"columns":[{"name":"n","type":"BIGINT"}],"rows":rows,
            "provenance":{"source_revision":"r1","sources":[],"sql":query.sql,"parameters":query.parameters,"scope":query.selection,"executed_at":"descriptive"}}});
    drop(rows);
    payload
}

#[test]
fn report_service_decoder_rejects_nonmaps_duplicates_and_huge_expansion() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for raw in [
        r#"["report",{"action":"list"}]"#,
        r#"{"operation":"report","request":{"action":"list","action":"list"}}"#,
        r#"{"operation":"report","request":{"action":"save","definition":[null,null,"N"]}}"#,
        r#"{"operation":"report_inspect","request":{"action":"list"},"dataset":null}"#,
        r#"{"operation":"report","request":{"action":"list"},"embedding_batch":{"vectors":[["x",[]]],"dimensions":1,"recipe":"r","device":"cpu","model":"m"}}"#,
    ] {
        assert!(decode(raw.as_bytes(), &work).is_err(), "{raw}");
    }
    let raw = serde_json::to_vec(&json!({"operation":"report","request":{"action":"list"},"query_result":{"columns":[],"rows":vec![vec![0];100],"provenance":{}}})).unwrap();
    let small = Work {
        max_bytes: raw.len() + 100,
        ..work
    };
    assert!(matches!(
        decode(&raw, &small),
        Err(Error::Store(super::super::Error::Work(
            topics::Error::Budget
        )))
    ));
}

#[test]
fn report_service_error_fields_remain_concrete() {
    // Error payloads stay usable by the parent's analytical-envelope mapper.
    let errors = [
        Error::Store(super::super::Error::Conflict),
        Error::Calendar(super::super::documents::Error::UpgradeRequired),
    ];
    for error in errors {
        match error {
            Error::Store(error) => assert!(matches!(error, super::super::Error::Conflict)),
            Error::Calendar(error) => assert!(matches!(
                error,
                super::super::documents::Error::UpgradeRequired
            )),
            _ => unreachable!(),
        }
    }
}
