use super::*;
use crate::core::questions::{lookups, steps};

fn plan() -> Plan {
    serde_json::from_str(r#"{
        "interpretation":"read chats about a decision", "outcome":"answer", "steps":[
            {"id":"notes", "need":"stored choices", "method":{"kind":"facts", "facet":"choice", "words":[]}},
            {"id":"claims", "need":"relevant choices", "method":{"kind":"extract", "of":["notes"], "focus":"the decision"}},
            {"id":"reading", "need":"context", "method":{"kind":"read_chats", "chats_from":"claims", "chats":1}}
        ]
    }"#).unwrap()
}

fn item(chat: &str) -> Item {
    Item {
        source_id: "source".into(),
        chat_id: Some(chat.into()),
        ..lookups::blank()
    }
}

#[test]
fn a_preview_uses_possible_input_chats_and_execution_only_the_finished_selection() {
    let plan = plan();
    plan.validate().unwrap();
    let mut notes = steps::begun(&plan.steps[0]);
    notes.items = vec![item("first"), item("second"), item("third")];
    let mut done = vec![notes];
    let reading = &plan.steps[2];
    let (preview, provisional) = selection(&plan, reading, &done, true).unwrap();
    assert!(provisional);
    assert_eq!(
        preview.unwrap().len(),
        3,
        "the one-chat limit applies after selection"
    );
    assert!(
        selection(&plan, reading, &done, false).is_err(),
        "execution must wait for claims"
    );
    let mut claims = steps::begun(&plan.steps[1]);
    claims.items = vec![item("third"), item("second")];
    done.push(claims);
    let (selected, provisional) = selection(&plan, reading, &done, false).unwrap();
    assert!(!provisional);
    let selected = selected.unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].chat_id, "third");
}

#[test]
fn missing_failed_and_empty_inputs_never_become_an_unfiltered_search() {
    let plan = plan();
    let reading = &plan.steps[2];
    assert!(selection(&plan, reading, &[], true).is_err());
    for state in [StepState::Failed, StepState::Waiting, StepState::Skipped] {
        let mut notes = steps::begun(&plan.steps[0]);
        notes.state = state;
        assert!(selection(&plan, reading, &[notes], true).is_err());
    }
    let claims = steps::begun(&plan.steps[1]);
    let (selected, provisional) = selection(&plan, reading, &[claims], false).unwrap();
    assert!(!provisional);
    assert_eq!(
        selected,
        Some(vec![]),
        "empty is a selection, never all history"
    );
}

#[tokio::test]
async fn resolved_pools_are_reused_but_provisional_pools_cannot_replace_the_actual_selection() {
    use axum::{Json, Router, routing::post};
    use serde_json::json;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let paths = crate::core::service_tests::paths(directory.path(), listener.local_addr().unwrap());
    let configuration = crate::config::load(paths.config.as_deref()).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let app = Router::new().route(
        "/v1/analytics/query",
        post(move || {
            let seen = Arc::clone(&seen);
            async move {
                seen.fetch_add(1, Ordering::SeqCst);
                Json(
                    json!({"columns":[], "rows":[], "truncated":false, "warnings":[],
                "provenance":{"source_revision":"fixture", "sources":[], "sql":"", "parameters":{},
                    "executed_at":"now", "scope":null, "excluded_undated_messages":0}}),
                )
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut run = Run::new(
        &configuration,
        None,
        crate::analytics::QueryScope::default(),
        "UTC".into(),
    );
    let plan = plan();
    let ask = Ask {
        question: "Which choice?",
        plan: &plan,
        approved: None,
        pricing: None,
        planning: crate::core::questions::estimate::Tokens::default(),
    };
    let mut notes = steps::begun(&plan.steps[0]);
    notes.items = vec![item("first"), item("second")];
    let mut done = vec![notes];
    let preview = pool(&mut run, &ask, &plan.steps[2], &done, true)
        .await
        .unwrap();
    assert_eq!(preview.chapters.len(), 2);
    assert!(
        run.reading_pool.get().is_none(),
        "a provisional pool is not reusable"
    );
    let mut claims = steps::begun(&plan.steps[1]);
    claims.items = vec![item("second")];
    done.push(claims);
    let selected = pool(&mut run, &ask, &plan.steps[2], &done, false)
        .await
        .unwrap();
    assert_eq!(selected.chapters.len(), 1);
    assert_eq!(selected.chapters[0].chat_id, "second");
    let count = calls.load(Ordering::SeqCst);
    assert!(count >= 2);
    let reused = pool(&mut run, &ask, &plan.steps[2], &done, false)
        .await
        .unwrap();
    assert_eq!(reused.chapters, selected.chapters);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        count,
        "reuse sends no additional lookups"
    );
    server.abort();
}
