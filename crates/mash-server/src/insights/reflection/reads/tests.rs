use super::*;
use axum::extract::FromRequestParts;

async fn asking() -> Asking {
    let (mut parts, ()) = axum::http::Request::new(()).into_parts();
    Asking::from_request_parts(&mut parts, &()).await.unwrap()
}

#[tokio::test]
async fn reflection_canonical_reads_refuse_expired_work_before_database_access() {
    let app = crate::insights::http_tests::app(None);
    let identity = app.nodes.current().tokens.values().next().unwrap().clone();
    let period = Period {
        start: "2026-11-01T00:00:00Z".into(),
        end: "2026-12-01T00:00:00Z".into(),
        time_zone: "UTC".into(),
    };
    let reader = Reader {
        app: &app,
        identity: &identity,
        client: None,
        asking: asking().await,
        nodes: None,
        period: &period,
        deadline: Instant::now(),
    };
    let error = reader.interruptions(None).await.err().unwrap();
    assert_eq!(
        error.1.error.message,
        "Reflection exceeded its execution deadline"
    );
    assert!(reader.memory(None).await.is_none());
    assert!(reader.fingerprint(QueryScope::default()).await.is_none());
}

#[test]
fn reflection_interruption_rows_reject_incomplete_negative_and_zero_counts() {
    let valid = vec![
        Scalar::Text("source".into()),
        Scalar::Text("chat".into()),
        Scalar::Integer(3),
    ];
    assert_eq!(required(interrupted(&valid)).count, 3);
    for count in [
        Scalar::Integer(-1),
        Scalar::Integer(0),
        Scalar::Null,
        Scalar::Text("NaN".into()),
    ] {
        let mut row = valid.clone();
        row[2] = count;
        assert!(interrupted(&row).is_err());
    }
    assert!(interrupted(&valid[..2]).is_err());
}

#[cfg(feature = "test-support")]
#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant endpoints"]
async fn reflection_canonical_signals_are_group_scoped_and_change_after_forget() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = crate::test_support::Service::start(directory.path()).await;
    fixture.seed(&chat()).await;
    let persisted = fixture
        .store
        .history()
        .chat_messages(&fixture.identity, "reflection-signals")
        .await
        .unwrap();
    assert_eq!(persisted.len(), 1);
    // Both groups use the same machine and chat IDs. A query that loses
    // group authorization would incorrectly count both sources below.
    let other_directory = tempfile::tempdir().unwrap();
    let other = crate::test_support::Service::start(other_directory.path()).await;
    other.seed(&chat()).await;
    let mut app = crate::insights::http_tests::app(None);
    app.store = fixture.store.clone();
    app.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
        blake3::hash(b"fixture-token"),
        fixture.identity.clone(),
    )]));
    let period = Period {
        start: "1970-01-01T00:00:00Z".into(),
        end: "1970-01-02T00:00:00Z".into(),
        time_zone: "UTC".into(),
    };
    let scope = || QueryScope {
        start: Some(0),
        end: Some(86_400_000),
        ..QueryScope::default()
    };
    let mut reader = Reader {
        app: &app,
        identity: &fixture.identity,
        client: None,
        asking: asking().await,
        nodes: Some(vec!["machine".into()]),
        period: &period,
        deadline: Instant::now() + std::time::Duration::from_secs(60),
    };
    let interrupted = required(reader.interruptions(Some(scope())).await).unwrap();
    assert_eq!(interrupted.len(), 1);
    assert_eq!(interrupted[0].chat_id, "reflection-signals");
    assert_eq!(interrupted[0].count, 1);
    let memory = reader.memory(Some(scope())).await.unwrap();
    assert_eq!(memory.records, Vec::new());
    assert_eq!(memory.links, Vec::new());
    let before = reader.fingerprint(scope()).await.unwrap();
    // Machine names are selectors constrained by the authenticated roster.
    reader.nodes = Some(vec!["another-groups-machine".into()]);
    assert!(reader.interruptions(Some(scope())).await.is_err());
    reader.nodes = Some(vec!["machine".into()]);
    let forgotten = fixture
        .store
        .forget(
            &fixture.identity,
            mash_protocol::shared::protocol::Forget {
                id: "reflection-signals".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    assert!(forgotten.forgotten);
    assert!(
        required(reader.interruptions(Some(scope())).await)
            .unwrap()
            .is_empty()
    );
    assert_ne!(before, reader.fingerprint(scope()).await.unwrap());
    other.cleanup().await;
    fixture.cleanup().await;
}

fn required<T>(result: Result<T, ApiError>) -> T {
    result.unwrap_or_else(|error| panic!("{}", error.1.error.message))
}

#[cfg(feature = "test-support")]
pub(in crate::insights::reflection) fn chat() -> mash_ingest::Chat {
    mash_ingest::Chat {
        id: "reflection-signals".into(),
        provider: mash_model::provider::Provider::Codex,
        source: mash_ingest::SourceIdentity::file("reflection-signals-fixture"),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: Some("Synthetic reflection signals".into()),
        created_at: None,
        updated_at: None,
        messages: vec![mash_ingest::NormalizedMessage {
            source: None,
            id: "interruption".into(),
            ordinal: 0,
            context: mash_model::message_context::MessageContext::Root,
            role: mash_model::role::Role::User,
            content: "[Request interrupted by user]".into(),
            dialogue_text: None,
            created_at: Some(1_000),
            attachments: Vec::new(),
            tools: mash_model::tools::Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        }]
        .into(),
    }
}
