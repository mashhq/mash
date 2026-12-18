//! Reuse frozen original public section envelopes, including rejected requests.
use super::*;
use serde_json::{Value, json};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Corpus {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    input: Value,
}
fn cases() -> Vec<Case> {
    serde_json::from_str::<Corpus>(include_str!("../../sections/service/oracles.json"))
        .unwrap()
        .cases
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 64 * 1024 * 1024,
    }
}
fn refused(body: &Value, work: &Work<'_>) -> Value {
    let error = decode(&serde_json::to_vec(body).unwrap(), work)
        .err()
        .expect("refused input");
    serde_json::from_slice(&error).unwrap()
}

#[test]
fn native_document_ingress_preserves_original_section_envelopes_and_rejects_unproven_scope() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let cases = cases();
    assert_eq!(cases.len(), 17);
    for case in cases {
        let result = decode(&serde_json::to_vec(&case.input).unwrap(), &work);
        // A richer selection without projected canonical identity was accepted
        // by Python, but cannot authorize a scoped native execution.
        if matches!(
            case.name.as_str(),
            "missing-model" | "wrong-kind" | "adopt-other-scope"
        ) {
            let error: Value = serde_json::from_slice(&result.err().unwrap()).unwrap();
            assert_eq!(error["error"]["code"], "invalid_request", "{}", case.name);
            continue;
        }
        let input = result.unwrap_or_else(|_| panic!("{} should decode", case.name));
        assert_eq!(
            serde_json::to_value(&input.definition).unwrap(),
            serde_json::to_value(
                serde_json::from_value::<Definition>(case.input["definition"].clone()).unwrap()
            )
            .unwrap()
        );
        assert_eq!(
            serde_json::to_value(&input.period.original).unwrap(),
            case.input["period"]
        );
        let mut canonical: Dataset = serde_json::from_value(case.input["dataset"].clone()).unwrap();
        assert!(
            input.claim.unwrap().matches(&mut canonical, &work).unwrap(),
            "{}",
            case.name
        );
    }
}

#[test]
fn native_document_claim_discards_uploaded_history_and_memory_and_detects_changes() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut body = cases().remove(0).input;
    body["dataset"]["messages"][0]["content"] = json!("synthetic upload only ".repeat(10_000));
    let raw = serde_json::to_vec(&body).unwrap();
    let mut input = decode(&raw, &work).unwrap_or_else(|_| panic!("valid bounded claim"));
    assert!(input.retained_bytes(&work).unwrap() < 16 * 1024);
    let mut data: Dataset = serde_json::from_value(body["dataset"].clone()).unwrap();
    assert!(
        input
            .claim
            .as_ref()
            .unwrap()
            .matches(&mut data, &work)
            .unwrap()
    );
    data.messages[0].content = "canonical dialogue differs".into();
    assert!(
        !input
            .claim
            .as_ref()
            .unwrap()
            .matches(&mut data, &work)
            .unwrap()
    );
    let before = input.retained_bytes(&work).unwrap();
    let capacity = input.definition.name.capacity();
    input.definition.name.reserve_exact(1_000_000);
    let growth = input.definition.name.capacity() - capacity;
    assert_eq!(input.retained_bytes(&work).unwrap() - before, growth);
}

#[test]
fn native_document_reads_derive_their_source_from_the_prepared_scope() {
    let signal = AtomicBool::new(false);
    let work = Work {
        max_bytes: 128 * 1024 * 1024,
        ..work(&signal)
    };
    let mut body = cases()
        .into_iter()
        .find(|case| case.input["operation"] == "document_read")
        .unwrap()
        .input;
    let object = body.as_object_mut().unwrap();
    for key in ["dataset", "memory", "interruptions"] {
        object.remove(key);
    }
    body["definition"]["scope"] = json!({"nodes":["fixture"],"projects":["example/project"]});
    let data = decode(&serde_json::to_vec(&body).unwrap(), &work).unwrap();
    assert!(data.claim.is_none());
    let state = super::super::state::State::open(data, None, &work).unwrap();
    let request = state.first.unwrap();
    assert_eq!(request.nodes.unwrap(), ["fixture"]);
    let selection = request.selection.unwrap();
    assert_eq!(selection.projects.unwrap(), ["example/project"]);
    assert!(matches!(
        selection.text,
        Some(mash_protocol::analytics::Text::Dialogue)
    ));
    assert_eq!(selection.start, Some(state.input.period.bounds_ms.0));
    assert_eq!(selection.end, Some(state.input.period.bounds_ms.1));
    assert!(state.projected.is_none());
    for (field, value) in [("memory", json!({})), ("dataset", Value::Null)] {
        let mut bad = body.clone();
        bad[field] = value;
        assert_eq!(refused(&bad, &work)["error"]["code"], "invalid_request");
    }
}

#[test]
fn native_document_ingress_refuses_ambiguous_records_cancellation_and_budget_overflow() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let body = cases().remove(0).input;
    for (field, value) in [
        ("definition", json!(["Report", {}, {}, "UTC", []])),
        (
            "period",
            json!(["2026-01-01T00:00:00Z", "2026-02-01T00:00:00Z", "UTC"]),
        ),
        ("memory", json!([[], [], null])),
        (
            "draft",
            json!({"kind":"questions","questions":[["bad positional record",[]]]}),
        ),
    ] {
        let mut invalid = body.clone();
        invalid[field] = value;
        assert_eq!(
            refused(&invalid, &work)["error"]["code"],
            "invalid_request",
            "{field}"
        );
    }
    let raw = serde_json::to_string(&body).unwrap();
    let duplicate = raw.replacen(
        "\"operation\":",
        "\"operation\":\"document_read\",\"operation\":",
        1,
    );
    assert!(decode(duplicate.as_bytes(), &work).is_err());
    assert!(
        decode(
            raw.as_bytes(),
            &Work {
                max_bytes: 1,
                ..work
            }
        )
        .is_err()
    );
    signal.store(true, Ordering::Relaxed);
    assert_eq!(refused(&body, &work)["error"]["code"], "cancelled");
}
