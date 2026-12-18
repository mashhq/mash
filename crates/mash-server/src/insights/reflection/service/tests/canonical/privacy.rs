//! A scoring response may arrive after canonical deletion and cache cleanup.
use super::*;

async fn snapshot(app: &App, identity: &Identity) -> mash_protocol::analytics::Dataset {
    let mut selection = QueryScope {
        start: Some(0),
        end: Some(86_400_000),
        ..QueryScope::default()
    }
    .selection();
    selection.text = Some(Text::Dialogue);
    source::read(
        app,
        identity,
        None,
        asking().await,
        &SourceQuery {
            nodes: Some(vec!["machine".into()]),
            selection: Some(selection),
        },
    )
    .await
    .unwrap_or_else(|error| panic!("{}", error.1.error.message))
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant endpoints"]
async fn incoming_score_tombstones_are_group_scoped_and_preserve_positions() {
    let left_dir = tempfile::tempdir().unwrap();
    let right_dir = tempfile::tempdir().unwrap();
    let left = crate::test_support::Service::start(left_dir.path()).await;
    let right = crate::test_support::Service::start(right_dir.path()).await;
    let chat = chat();
    left.seed(&chat).await;
    right.seed(&chat).await;
    let removed = left
        .store
        .forget(
            &left.identity,
            mash_protocol::shared::protocol::Forget {
                id: chat.id.clone(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    assert!(removed.forgotten);
    let ids = ["unrelated", chat.id.as_str(), chat.id.as_str()];
    let left_positions = left
        .store
        .history()
        .forgotten_chat_positions(&left.identity, &ids)
        .await
        .unwrap();
    let right_positions = right
        .store
        .history()
        .forgotten_chat_positions(&right.identity, &ids)
        .await
        .unwrap();
    let empty = left
        .store
        .history()
        .forgotten_chat_positions(&left.identity, &[])
        .await
        .unwrap();
    let excessive = left
        .store
        .history()
        .forgotten_chat_positions(&left.identity, &vec!["chat"; 12_001])
        .await;
    left.cleanup().await;
    right.cleanup().await;
    assert_eq!(left_positions, vec![1, 2]);
    assert_eq!(right_positions, [] as [usize; 0]);
    assert_eq!(empty, [] as [usize; 0]);
    assert!(excessive.is_err());
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant endpoints"]
async fn reflection_late_paid_response_cannot_restore_forgotten_score_input() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = crate::test_support::Service::start(directory.path()).await;
    let forgotten = chat();
    fixture.seed(&forgotten).await;
    let mut kept = chat();
    kept.id = "kept-score-chat".into();
    kept.source = mash_ingest::SourceIdentity::file("kept-score-fixture");
    for message in kept.messages.inline_mut() {
        message.id = format!("kept-{}", message.id);
    }
    fixture.seed(&kept).await;
    let root = tempfile::tempdir().unwrap();
    let mut app = crate::insights::http_tests::app(None);
    app.store = fixture.store.clone();
    app.insights_reports = Some(Arc::new(root.path().to_path_buf()));
    app.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
        blake3::hash(b"fixture-token"),
        fixture.identity.clone(),
    )]));
    let dataset = snapshot(&app, &fixture.identity).await;
    let score = |chat: &str, input: &str| {
        let message = dataset
            .messages
            .iter()
            .find(|message| message.chat_id == chat)
            .unwrap();
        serde_json::json!({"ref":{"source_id":message.source_id,"chat_id":chat,"message_id":message.id},"score":0.6,"input":input})
    };
    let forgotten_score = score(&forgotten.id, "forgotten-private-input");
    let kept_score = score(&kept.id, "unaffected-paid-input");
    let body = serde_json::json!({"operation":"reflection",
        "period":{"start":"1970-01-01T00:00:00Z","end":"1970-01-02T00:00:00Z","time_zone":"UTC"},
        "nodes":["machine"],"dataset":dataset,
        "pushback":{"service":"typesafe","model":"fixture","scorer":"fixture","threshold":0.5,
            "input_tokens":123,"scores":[forgotten_score,kept_score]}
    });
    let removed = app
        .store
        .forget(
            &fixture.identity,
            mash_protocol::shared::protocol::Forget {
                id: forgotten.id.clone(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    assert!(removed.forgotten);
    crate::insights::forget_reflections(
        &app,
        &fixture.identity.group_id,
        mash_protocol::insights::forget::Forgot::Chat(&forgotten.id),
    )
    .await;

    // This is a new request admitted AFTER the successful canonical cleanup,
    // carrying a response computed from the old snapshot. No model is called.
    let signal = Arc::new(AtomicBool::new(false));
    let input = input::decode(&serde_json::to_vec(&body).unwrap(), &work(&signal))
        .unwrap()
        .unwrap();
    let response = answer(&app, &fixture.identity, root.path(), input, signal).await;
    assert_eq!(response["ok"], false, "{response}");
    let private = root
        .path()
        .join(
            blake3::hash(fixture.identity.group_id.as_bytes())
                .to_hex()
                .as_str(),
        )
        .join("reflections");
    let scores: Vec<_> = std::fs::read_dir(private)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with(".scores.json")
        })
        .collect();
    assert_eq!(scores.len(), 1, "unaffected paid work must remain durable");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&scores[0]).unwrap()).unwrap();
    fixture.cleanup().await;
    assert_eq!(saved["pushback"]["scores"], serde_json::json!([kept_score]));
    assert_eq!(saved["pushback"]["input_tokens"], 123);
}
