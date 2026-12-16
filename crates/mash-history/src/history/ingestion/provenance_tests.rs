use super::tests::{begin, message, start, upload};
use super::{HistoryStore, Identity};
use crate::provider::Provider;
use mash_ingest::ingestion::Command;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_provenance_private_spans_are_not_staged() {
    use mash_model::provenance::{ChatOrigin, MessageSource, Participant};
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "private-source".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut begin = begin("scan", "attempt");
    if let Command::BeginSource { chat, .. } = &mut begin {
        chat.delivery = Some(ChatOrigin {
            platform: "slack".into(),
            conversation: None,
            workspace_id: None,
            channel_id: Some("C1<private>secret-channel</private>".into()),
            thread_id: None,
            continued_from: None,
        });
    }
    let mut row = message("ordinary dialogue");
    row.source = Some(MessageSource {
        participant: Some(Participant {
            id: "U1".into(),
            name: Some("<private>secret-name</private>".into()),
        }),
        source_message_id: None,
    });
    for (index, command) in [
        start("scan"),
        begin,
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![row],
        },
    ]
    .into_iter()
    .enumerate()
    {
        store
            .ingest(&identity, &upload(index as u64 + 1, command))
            .await
            .unwrap();
    }
    let metadata: String =
        sqlx::query_scalar("SELECT metadata::text FROM mash.ingestion_attempts WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    let message: String =
        sqlx::query_scalar("SELECT message::text FROM mash.ingestion_messages WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert!(!metadata.contains("secret-channel"));
    assert!(!message.contains("secret-name"));
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "the same source is ingested, exported and restored to verify its provenance"
)]
async fn postgres_custom_provenance_survives_ingestion_and_archive() {
    use mash_model::provenance::{ChatOrigin, Conversation, MessageSource, Participant};
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let source = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "source".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&source).await.unwrap();
    let origin = ChatOrigin {
        platform: "slack".into(),
        conversation: Some(Conversation::Thread),
        workspace_id: None,
        channel_id: Some("C1".into()),
        thread_id: Some("T1".into()),
        continued_from: Some("custom:hermes:older".into()),
    };
    let provenance = MessageSource {
        participant: Some(Participant {
            id: "U1".into(),
            name: Some("James".into()),
        }),
        source_message_id: Some("M1".into()),
    };
    let mut row = message("hello\0world");
    row.source = Some(provenance.clone());
    let mut start = start("scan");
    if let Command::StartScan { provider, .. } = &mut start {
        *provider = Provider::Custom;
    }
    let mut begin = begin("scan", "attempt");
    if let Command::BeginSource { source, chat, .. } = &mut begin {
        source.provider = Provider::Custom;
        chat.id = "custom:hermes:session".into();
        chat.title = Some("title\0with NUL".into());
        chat.enrichment.title = Some(mash_ingest::enrichment::Origin::Unknown);
        chat.delivery = Some(origin.clone());
    }
    for (index, command) in [
        start,
        begin,
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![row],
        },
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: 1,
        },
        Command::FinishScan {
            scan: "scan".into(),
            complete: true,
        },
    ]
    .into_iter()
    .enumerate()
    {
        store
            .ingest(&source, &upload(index as u64 + 1, command))
            .await
            .unwrap();
    }
    let chat_id = "custom:hermes:session";
    assert_eq!(
        store
            .chat_metadata(&source, chat_id)
            .await
            .unwrap()
            .unwrap()
            .metadata
            .delivery
            .as_ref(),
        Some(&origin)
    );
    assert_eq!(
        store.chat_messages(&source, chat_id).await.unwrap()[0]
            .source
            .as_ref(),
        Some(&provenance)
    );

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("history.jsonl");
    let manifest = store.export_archive(&source, &path).await.unwrap();
    assert_eq!(manifest.format_version, 3);
    let target = Identity {
        node_id: "target".into(),
        ..source.clone()
    };
    store.admit(&target).await.unwrap();
    store
        .import_archive(
            &target,
            &crate::shared::protocol::archive::Import {
                operation_id: "restore".into(),
                digest: manifest.digest,
            },
            &path,
        )
        .await
        .unwrap();
    assert_eq!(
        store
            .chat_metadata(&target, chat_id)
            .await
            .unwrap()
            .unwrap()
            .metadata
            .delivery
            .as_ref(),
        Some(&origin)
    );
    assert_eq!(
        store.chat_messages(&target, chat_id).await.unwrap()[0]
            .source
            .as_ref(),
        Some(&provenance)
    );
    // A later contribution can replace the visible facts while the archive
    // still needs to preserve the original source's provenance and NUL text.
    for sql in [
        "UPDATE mash.chats SET delivery=NULL WHERE group_id=$1 AND node_id=$2",
        "UPDATE mash.message_payloads SET source=NULL WHERE group_id=$1 AND node_id=$2",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(&source.group_id)
            .bind(&source.node_id)
            .execute(&store.pool)
            .await
            .unwrap();
    }
    let path = temp.path().join("source-only.jsonl");
    assert_eq!(
        store
            .export_archive(&source, &path)
            .await
            .unwrap()
            .format_version,
        3
    );
}
