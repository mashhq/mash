use super::{HistoryStore, Identity, tests::*};
use crate::history::analytics::{Limits, Query, Scalar, Selection, SourceQuery};
use base64::Engine as _;
use mash_silver::{enrichment::Origin, ingestion::Command};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and analytical reader"]
#[expect(
    clippy::too_many_lines,
    reason = "one source follows exact native receipt, archive and analytical boundaries"
)]
async fn postgres_nul_history_survives_native_replay_archive_and_analytics() {
    let owner = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&owner, &reader)
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "nul-source".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let text = "before\0after literal \\0 and \\u0000 ␀ café";
    let mut row = message(text);
    row.dialogue_text = Some(text.into());
    row.tools = crate::tools::Activity::call(
        Some("read"),
        Some("call"),
        Some(&serde_json::json!({"text": text, "nul\0key": text, "slash\\0key": "retained"})),
    );
    let data = b"attachment\0bytes";
    let digest = blake3::hash(data).to_hex().to_string();
    let metadata = crate::attachments::Metadata {
        id: digest.clone(),
        name: text.into(),
        media_type: "text/plain".into(),
        availability: crate::attachments::Availability::Retained,
        bytes: Some(data.len() as u64),
        digest: Some(digest.clone()),
        redacted: true,
    };
    row.attachments.push(crate::attachments::Source::Retained {
        metadata: metadata.clone(),
    });
    let mut begin = begin("scan", "attempt");
    if let Command::BeginSource { chat, .. } = &mut begin {
        chat.title = Some(text.into());
        chat.project = Some(text.into());
        chat.repository = Some(text.into());
        chat.enrichment.title = Some(Origin::Unknown);
        chat.enrichment.project = Some(Origin::SourceMetadata {
            field: mash_silver::enrichment::SourceField::Cwd,
        });
        chat.enrichment.repository = Some(Origin::Unknown);
    }
    let commands = [
        start("scan"),
        begin,
        Command::AppendAttachment {
            attempt: "attempt".into(),
            metadata,
            data: base64::engine::general_purpose::STANDARD.encode(data),
        },
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![row.clone()],
        },
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: 1,
        },
        Command::FinishScan {
            scan: "scan".into(),
            complete: true,
        },
    ];
    for (offset, command) in commands.into_iter().enumerate() {
        let upload = upload(offset as u64 + 1, command);
        let receipt = store.ingest(&identity, &upload).await.unwrap();
        assert_eq!(receipt.outcome, mash_silver::ingestion::Outcome::Applied);
        assert_eq!(store.ingest(&identity, &upload).await.unwrap(), receipt);
    }
    let messages = store.chat_messages(&identity, "chat").await.unwrap();
    assert_eq!(messages[0].content, text);
    assert_eq!(messages[0].projection, text);
    assert_eq!(messages[0].tools, row.tools);
    assert_eq!(
        store
            .chat(&identity, "chat")
            .await
            .unwrap()
            .unwrap()
            .title
            .as_deref(),
        Some(text)
    );
    assert_eq!(
        store.catalog(&identity).await.unwrap()[0]
            .metadata
            .project
            .as_deref(),
        Some(text)
    );
    let request = Query {
        nodes: None,
        selection: None,
        sql: "SELECT content,dialogue_text FROM messages".into(),
        parameters: std::collections::BTreeMap::default(),
        limits: Limits::default(),
    };
    let answer = store
        .analyze(&identity, std::slice::from_ref(&identity.node_id), &request)
        .await
        .unwrap();
    assert_eq!(
        answer.rows,
        vec![vec![Scalar::Text(text.replace('\0', "␀")); 2]]
    );
    assert_eq!(answer.warnings.len(), 1);
    assert!(answer.warnings[0].contains("NUL"));
    let dataset = store
        .analytics_source(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &SourceQuery::default(),
        )
        .await
        .unwrap();
    assert_eq!(dataset.warnings, answer.warnings);
    let empty = store
        .analytics_source(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &SourceQuery {
                nodes: None,
                selection: Some(Selection {
                    start: Some(2000),
                    ..Selection::default()
                }),
            },
        )
        .await
        .unwrap();
    assert!(empty.messages.is_empty());
    assert_eq!(empty.warnings, [] as [String; 0]);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("nul.ndjson");
    let manifest = store.export_archive(&identity, &path).await.unwrap();
    let target = Identity {
        node_id: "nul-restored".into(),
        ..identity.clone()
    };
    store.admit(&target).await.unwrap();
    let import = crate::shared::protocol::archive::Import {
        operation_id: "nul".into(),
        digest: manifest.digest,
    };
    let receipt = store.import_archive(&target, &import, &path).await.unwrap();
    assert_eq!(
        store.import_archive(&target, &import, &path).await.unwrap(),
        receipt
    );
    let restored = store.chat_messages(&target, "chat").await.unwrap();
    assert_eq!(
        serde_json::to_value(&restored).unwrap(),
        serde_json::to_value(&messages).unwrap()
    );
    let source_message: sqlx::types::Json<mash_silver::NormalizedMessage> = sqlx::query_scalar(
        "SELECT message FROM mash.source_messages WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&target.group_id)
    .bind(&target.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(source_message.0.content, text);
    assert_eq!(source_message.0.tools, row.tools);
    assert_eq!(source_message.0.attachments, row.attachments);
    assert_eq!(
        store
            .attachment(&target, "message", &digest)
            .await
            .unwrap()
            .as_deref(),
        Some(data.as_slice())
    );
    store.forget(&target, "chat").await.unwrap();
    assert!(
        store
            .attachment(&target, "message", &digest)
            .await
            .unwrap()
            .is_none()
    );
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}
