use super::*;
use crate::{message_context::MessageContext, provider::Provider, role::Role, tools::Activity};
use mash_silver::{
    NormalizedMessage,
    enrichment::{Evidence, Timestamps},
    ingestion::{Chat, Command, Source, Stamp},
};

fn upload(sequence: u64, command: Command) -> Upload {
    Upload::new("installation".into(), sequence, command).unwrap()
}

fn begin(scan: &str, attempt: &str) -> Command {
    Command::BeginSource {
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
            interpretation_version: mash_silver::certificate::INTERPRETATION_VERSION,
        },
        chat: Box::new(Chat {
            id: "chat".into(),
            title: None,
            project: None,
            repository: None,
            created_at: None,
            updated_at: None,
            subagent: None,
            ssh_copy: false,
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

fn message(text: &str) -> NormalizedMessage {
    NormalizedMessage {
        id: "message".into(),
        ordinal: 0,
        role: Role::User,
        context: MessageContext::Root,
        content: text.into(),
        dialogue_text: None,
        created_at: Some(1000),
        attachments: Vec::new(),
        tools: Activity::default(),
    }
}

fn start(scan: &str) -> Command {
    Command::StartScan {
        scan: scan.into(),
        provider: Provider::Codex,
        interpretation_version: mash_silver::certificate::INTERPRETATION_VERSION,
        authoritative: true,
        cutoff_modified_ns: None,
    }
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
        group_id: crate::shared::silver_store::token().unwrap(),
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
