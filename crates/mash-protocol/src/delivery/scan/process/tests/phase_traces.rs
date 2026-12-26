use super::*;
use crate::delivery::scan::{Policy, run_scan, tests::recording_service};

#[tokio::test]
async fn rejected_delta_is_replayed_while_a_later_batch_reply_waits() {
    use tracing::instrument::WithSubscriber as _;
    let root = tempfile::tempdir().unwrap();
    launcher(root.path(), "claude-code");
    let bundled = Catalog::from_readers(manifest::load(root.path()).unwrap());
    let (config, seen) =
        recording_service(Some(mash_model::service_protocol::PROTOCOL), true).await;
    let options = IndexOptions {
        providers: [(Provider::ClaudeCode, vec![root.path().to_owned()])].into(),
        roots_are_authoritative: false,
        since_days: None,
        reach: Reach::Everything,
    };
    let policy = Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
        parallel_reads: 2,
    };
    let queue = root.path().join("queue");
    native_frames(root.path(), &[("grown", 1)], false);
    let first = run_scan(
        &config,
        &queue,
        options.clone(),
        policy.clone(),
        Packages::default(),
        &bundled,
        false,
    )
    .await
    .unwrap();
    assert_eq!(first.uploaded_sources, 1);
    assert!(matches!(
        requests(root.path()).as_slice(),
        [
            connector::Request::Hello { .. },
            connector::Request::Configure { .. },
            connector::Request::Scan { .. },
            connector::Request::Read { .. },
            connector::Request::Stop {},
        ]
    ));
    seen.lock().unwrap().clear();

    native_frames(root.path(), &[("grown", 2), ("next", 1)], true);
    let (bytes, dispatcher) = mash_search::observability::test_support::capture();
    let second = run_scan(
        &config,
        &queue,
        options,
        policy,
        Packages::default(),
        &bundled,
        false,
    )
    .with_subscriber(dispatcher)
    .await
    .unwrap();
    assert_eq!((second.uploaded_sources, second.rejected_sources), (2, 0));
    let sent: Vec<_> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|kind| kind.starts_with("begin") || kind.starts_with("commit"))
        .cloned()
        .collect();
    assert_eq!(
        sent,
        [
            "begin-delta",
            "commit-rejected",
            "begin-source",
            "commit-source",
            "begin-source",
            "commit-source",
        ]
    );
    assert!(matches!(requests(root.path()).as_slice(), [
        connector::Request::Hello { .. }, connector::Request::Configure { .. },
        connector::Request::Scan { .. }, connector::Request::SetParseCache { directory },
        connector::Request::ReadBatch { reads },
        connector::Request::Stop {},
    ] if reads.len() == 2 && *directory == queue.join("reader-cache")));

    assert_capture_trace(&bytes.lock().unwrap(), root.path());
}

fn assert_capture_trace(bytes: &[u8], root: &Path) {
    let output = std::str::from_utf8(bytes).unwrap();
    let events: Vec<_> = output
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect();
    let closed: Vec<_> = events
        .iter()
        .filter(|event| event["fields"]["message"] == "close")
        .collect();
    let has_phase = |name, parent| {
        closed.iter().any(|event| {
            event["span"]["name"] == name
                && event["fields"]["time.idle"].is_string()
                && event["spans"]
                    .as_array()
                    .is_some_and(|spans| spans.iter().any(|span| span["name"] == parent))
        })
    };
    assert!(has_phase("connector_stage_batch", "connector_read"));
    assert!(has_phase("connector_snapshot", "connector_capture"));
    assert!(has_phase("connector_enqueue", "connector_publish"));
    assert!(has_phase("ingestion_drain", "connector_publish"));
    assert!(has_phase("ingestion_upload", "ingestion_drain"));
    assert!(has_phase("shared_http_request", "ingestion_upload"));
    assert!(closed.iter().any(|event| {
        event["span"]["name"] == "connector_enqueue"
            && event["span"]["whole"].as_bool() == Some(true)
    }));
    let first_publish = events
        .iter()
        .position(|event| {
            event["span"]["name"] == "connector_publish" && event["fields"]["message"] == "new"
        })
        .unwrap();
    let mut during_publish = events[first_publish + 1..].iter().take_while(|event| {
        event["span"]["name"] != "connector_publish" || event["fields"]["message"] != "close"
    });
    assert!(during_publish.any(|event| {
        event["span"]["name"] == "connector_snapshot" && event["fields"]["message"] == "new"
    }));
    assert!(!output.contains(root.to_str().unwrap()));
}
