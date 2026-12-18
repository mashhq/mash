use super::super::{input, period};
use super::*;
#[cfg(feature = "test-support")]
mod canonical;
use axum::extract::FromRequestParts;
use mash_protocol::insights::reflection::MemoryRows;
use std::{sync::atomic::AtomicBool, time::Duration};

fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: budget::DECODED_BYTES,
    }
}
fn facts(nodes: Option<Vec<String>>, work: &Work<'_>) -> Input {
    Input {
        operation: input::Operation::Facts {
            fingerprint: "untrusted uploaded cache key".into(),
        },
        period: period::resolve(
            &mash_protocol::insights::reflection::Period {
                start: "2026-11-01T00:00:00Z".into(),
                end: "2026-12-01T00:00:00Z".into(),
                time_zone: "UTC".into(),
            },
            work,
        )
        .unwrap(),
        scope: None,
        nodes,
        claim: None,
    }
}
async fn asking() -> Asking {
    let (mut parts, ()) = axum::http::Request::new(()).into_parts();
    Asking::from_request_parts(&mut parts, &()).await.unwrap()
}
#[test]
fn reflection_service_identity_matches_released_json_memory_term() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for reads in [None, Some(Vec::new())] {
        let rows = MemoryRows {
            records: Vec::new(),
            links: Vec::new(),
            reads,
        };
        let bytes = serde_json::to_vec(&rows).unwrap();
        let expected = format!("v3:history:{}", &blake3::hash(&bytes).to_hex()[..32]);
        assert_eq!(
            state::identity(Some("v3:history".into()), Some(&rows), &work).unwrap(),
            Some(expected)
        );
    }
    assert_eq!(
        state::identity(Some("v3:history".into()), None, &work)
            .unwrap()
            .as_deref(),
        Some("v3:history:-")
    );
    assert!(state::identity(None, None, &work).unwrap().is_none());
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(state::identity(None, None, &work).is_err());
    assert!(state::identity(Some("history".into()), None, &work).is_err());
    let rows = MemoryRows {
        records: Vec::new(),
        links: Vec::new(),
        reads: None,
    };
    assert!(state::identity(Some("history".into()), Some(&rows), &work).is_err());
}
#[tokio::test]
async fn reflection_service_refuses_other_machine_before_creating_group_storage() {
    let app = crate::insights::http_tests::app(None);
    let identity = app.nodes.current().tokens.values().next().unwrap().clone();
    let root = tempfile::tempdir().unwrap();
    let signal = Arc::new(AtomicBool::new(false));
    let input = facts(Some(vec!["another-groups-machine".into()]), &work(&signal));
    let answer = Request {
        app: &app,
        identity: &identity,
        client: None,
        asking: asking().await,
        reports: Some(root.path()),
        deadline: work(&signal).deadline,
        cancelled: signal,
    }
    .run(
        input,
        app.insights_capacity.clone().acquire_owned().await.unwrap(),
    )
    .await
    .unwrap_or_else(|error| panic!("{}", error.1.error.message));
    let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
    assert_eq!(answer["error"]["code"], "unknown_selection");
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
    assert_eq!(app.insights_capacity.available_permits(), 2);
}
#[tokio::test]
async fn reflection_service_transport_deadline_precedes_storage_or_database_work() {
    let app = crate::insights::http_tests::app(None);
    let identity = app.nodes.current().tokens.values().next().unwrap().clone();
    let root = tempfile::tempdir().unwrap();
    let signal = Arc::new(AtomicBool::new(false));
    let input = facts(None, &work(&signal));
    let answer = Request {
        app: &app,
        identity: &identity,
        client: None,
        asking: asking().await,
        reports: Some(root.path()),
        deadline: Instant::now(),
        cancelled: signal,
    }
    .run(
        input,
        app.insights_capacity.clone().acquire_owned().await.unwrap(),
    )
    .await
    .unwrap_or_else(|error| panic!("{}", error.1.error.message));
    let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
    assert_eq!(answer["error"]["code"], "deadline");
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn reflection_service_identity_propagates_stopped_work_instead_of_a_cache_miss() {
    let app = crate::insights::http_tests::app(None);
    let identity = app.nodes.current().tokens.values().next().unwrap().clone();
    let signal = Arc::new(AtomicBool::new(false));
    let state = state::State::open(
        facts(None, &work(&signal)),
        &["machine".into()],
        None,
        &work(&signal),
    )
    .unwrap_or_else(|error| panic!("{}", String::from_utf8_lossy(&error)));
    signal.store(true, std::sync::atomic::Ordering::Relaxed);
    let request = Request {
        app: &app,
        identity: &identity,
        client: None,
        asking: asking().await,
        reports: None,
        deadline: work(&signal).deadline,
        cancelled: signal,
    };
    let (answer, permit) = request
        .identity(
            &state,
            app.insights_capacity.clone().acquire_owned().await.unwrap(),
        )
        .await
        .unwrap_or_else(|error| panic!("{}", error.1.error.message))
        .unwrap();
    let answer: serde_json::Value = serde_json::from_slice(&answer.unwrap_err()).unwrap();
    assert_eq!(answer["error"]["code"], "cancelled");
    drop(permit);
    assert_eq!(app.insights_capacity.available_permits(), 2);
}
