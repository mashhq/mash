use super::*;
use crate::{message_context::MessageContext, provider::Provider, role::Role, tools::Activity};
use mash_silver::{
    NormalizedMessage,
    enrichment::{Evidence, Timestamps},
    ingestion::{Chat, Command, Source, Stamp},
};

pub(super) fn upload(sequence: u64, command: Command) -> Upload {
    Upload::new("installation".into(), sequence, command).unwrap()
}

pub(super) fn begin(scan: &str, attempt: &str) -> Command {
    Command::BeginSource {
        base: None,
        scan: scan.into(),
        attempt: attempt.into(),
        source: Source {
            provider: Provider::Codex,
            key: "a".repeat(64),
        },
        stamp: Stamp {
            size_bytes: 10,
            modified_ns: 100,
            fingerprint: "source".into(),
            interpretation_version: mash_silver::certificate::interpretation_version(
                Provider::Codex,
            ),
        },
        chat: Box::new(Chat {
            delivery: None,
            id: "chat".into(),
            source_session: Some("native-session".into()),
            title: None,
            project: None,
            main_project: None,
            repository: None,
            created_at: None,
            updated_at: None,
            subagent: None,
            ssh_copy: false,
            started: mash_model::chat_start::ChatStart::default(),
            enrichment: Evidence {
                version: 1,
                title: None,
                project: None,
                repository: None,
                timestamps: Some(Timestamps {
                    created_at: None,
                    updated_at: None,
                }),
            },
        }),
    }
}

pub(super) fn message(text: &str) -> NormalizedMessage {
    NormalizedMessage {
        source: None,
        id: "message".into(),
        ordinal: 0,
        role: Role::User,
        context: MessageContext::Root,
        content: text.into(),
        dialogue_text: None,
        created_at: Some(1000),
        attachments: Vec::new(),
        tools: Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    }
}

pub(super) fn start(scan: &str) -> Command {
    Command::StartScan {
        scan: scan.into(),
        provider: Provider::Codex,
        interpretation_version: mash_silver::certificate::interpretation_version(Provider::Codex),
        authoritative: true,
        cutoff_modified_ns: None,
        selection: mash_silver::ingestion::Selection::Everything,
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_ingestion_attachment_reads_require_current_message_and_machine() {
    use base64::Engine as _;
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "attachments".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let data = b"retained text";
    let digest = blake3::hash(data).to_hex().to_string();
    let metadata = crate::attachments::Metadata {
        id: digest.clone(),
        name: "file.txt".into(),
        media_type: "text/plain".into(),
        availability: crate::attachments::Availability::Retained,
        bytes: Some(data.len() as u64),
        digest: Some(digest.clone()),
        redacted: true,
    };
    let mut row = message("hello");
    row.attachments.push(crate::attachments::Source::Retained {
        metadata: metadata.clone(),
    });
    let commands = [
        start("scan"),
        begin("scan", "attempt"),
        Command::AppendAttachment {
            attempt: "attempt".into(),
            metadata,
            data: base64::engine::general_purpose::STANDARD.encode(data),
        },
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![row],
        },
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: 1,
        },
    ];
    for (index, command) in commands.into_iter().enumerate() {
        store
            .ingest(&identity, &upload(index as u64 + 1, command))
            .await
            .unwrap();
    }
    assert_eq!(
        store
            .attachment(&identity, "message", &digest)
            .await
            .unwrap()
            .as_deref(),
        Some(data.as_slice())
    );
    assert!(
        store
            .attachment(&identity, "unknown-message", &digest)
            .await
            .unwrap()
            .is_none()
    );
    let other = Identity {
        node_id: "other".into(),
        ..identity.clone()
    };
    assert!(
        store
            .attachment(&other, "message", &digest)
            .await
            .unwrap()
            .is_none()
    );
    let session: Option<String> = sqlx::query_scalar(
        "SELECT source_session FROM mash.chats WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(session.as_deref(), Some("native-session"));
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_ingestion_empty_source_observation_after_scan_supersession() {
    let store = HistoryStore::open(
        &std::env::var("MASH_TEST_POSTGRES_URL").expect("disposable PostgreSQL URL"),
    )
    .await
    .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "machine".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let Command::BeginSource { source, stamp, .. } = begin("abandoned", "attempt") else {
        unreachable!()
    };
    let commands = [
        start("abandoned"),
        begin("abandoned", "attempt"),
        start("replacement"),
        Command::RemoveSource {
            scan: "replacement".into(),
            source: source.clone(),
            stamp: stamp.clone(),
        },
        Command::FinishScan {
            scan: "replacement".into(),
            complete: true,
        },
        start("next"),
        Command::ObserveSource {
            scan: "next".into(),
            source,
            stamp,
        },
        Command::FinishScan {
            scan: "next".into(),
            complete: true,
        },
    ];
    for (index, command) in commands.into_iter().enumerate() {
        let receipt = store
            .ingest(&identity, &upload(index as u64 + 1, command))
            .await
            .unwrap();
        assert_eq!(receipt.history_revision, 0);
    }
    let staged: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.ingestion_attempts WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(staged, 0);
    let empty: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.source_contributions WHERE group_id=$1 AND chat_id IS NULL",
    )
    .bind(&identity.group_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(empty, 1);
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one durable operation sequence verifies retries and rollback at the actual transaction boundary"
)]
async fn postgres_ingestion_receipts_and_interrupted_source_replacement() {
    let store = HistoryStore::open(
        &std::env::var("MASH_TEST_POSTGRES_URL").expect("disposable PostgreSQL URL"),
    )
    .await
    .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "machine".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let first = upload(1, start("scan"));
    let receipt = store.ingest(&identity, &first).await.unwrap();
    assert_eq!(receipt.history_revision, 0);
    assert_eq!(store.ingest(&identity, &first).await.unwrap(), receipt);
    assert!(
        store
            .ingest(&identity, &upload(1, start("changed")))
            .await
            .is_err()
    );
    assert!(
        store
            .ingest(&identity, &upload(3, begin("scan", "attempt")))
            .await
            .is_err()
    );
    let second = upload(2, begin("scan", "attempt"));
    // Fail after command application and receipt insertion, before COMMIT.
    let mut transaction = store.write(&identity).await.unwrap();
    accept(&mut transaction, &identity, &second).await.unwrap();
    transaction.rollback().await.unwrap();
    store.ingest(&identity, &second).await.unwrap();
    store
        .ingest(
            &identity,
            &upload(
                3,
                Command::AppendMessages {
                    attempt: "attempt".into(),
                    offset: 0,
                    messages: vec![message("first")],
                },
            ),
        )
        .await
        .unwrap();
    assert_eq!(store.counts(&identity).await.unwrap().messages, 0);
    let commit = upload(
        4,
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: 1,
        },
    );
    let receipt = store.ingest(&identity, &commit).await.unwrap();
    assert_eq!(receipt.history_revision, 1);
    assert_eq!(store.ingest(&identity, &commit).await.unwrap(), receipt);
    crate::history::tests::message_analytics::assert_projection(&store, &identity).await;
    store
        .ingest(&identity, &upload(5, begin("scan", "replacement")))
        .await
        .unwrap();
    store
        .ingest(
            &identity,
            &upload(
                6,
                Command::AppendMessages {
                    attempt: "replacement".into(),
                    offset: 0,
                    messages: vec![message("replacement")],
                },
            ),
        )
        .await
        .unwrap();
    assert_eq!(
        store.chat_messages(&identity, "chat").await.unwrap()[0].content,
        "first"
    );
    let commit = upload(
        7,
        Command::CommitSource {
            attempt: "replacement".into(),
            messages: 1,
        },
    );
    let mut transaction = store.write(&identity).await.unwrap();
    accept(&mut transaction, &identity, &commit).await.unwrap();
    transaction.rollback().await.unwrap();
    crate::history::tests::message_analytics::assert_projection(&store, &identity).await;
    assert_eq!(
        store.chat_messages(&identity, "chat").await.unwrap()[0].content,
        "first"
    );
    assert_eq!(
        store
            .ingest(&identity, &commit)
            .await
            .unwrap()
            .history_revision,
        2
    );
    assert_eq!(
        store.chat_messages(&identity, "chat").await.unwrap()[0].content,
        "replacement"
    );
    crate::history::tests::message_analytics::assert_projection(&store, &identity).await;
    store
        .ingest(
            &identity,
            &upload(
                8,
                Command::FinishScan {
                    scan: "scan".into(),
                    complete: true,
                },
            ),
        )
        .await
        .unwrap();
    store
        .ingest(&identity, &upload(9, start("incomplete")))
        .await
        .unwrap();
    store
        .ingest(
            &identity,
            &upload(
                10,
                Command::FinishScan {
                    scan: "incomplete".into(),
                    complete: false,
                },
            ),
        )
        .await
        .unwrap();
    assert_eq!(store.counts(&identity).await.unwrap().messages, 1);
    store
        .ingest(&identity, &upload(11, start("complete")))
        .await
        .unwrap();
    store
        .ingest(
            &identity,
            &upload(
                12,
                Command::FinishScan {
                    scan: "complete".into(),
                    complete: true,
                },
            ),
        )
        .await
        .unwrap();
    assert_eq!(store.counts(&identity).await.unwrap().messages, 0);
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}
