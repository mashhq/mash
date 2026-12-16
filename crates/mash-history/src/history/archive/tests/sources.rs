use super::*;
use crate::{attachments, message_context::MessageContext, provider::Provider, tools::Activity};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mash_ingest::{
    NormalizedMessage,
    ingestion::{Chat, Command, Source, Stamp, Upload},
};

fn contribution() -> Source {
    Source {
        provider: Provider::Codex,
        key: "a".repeat(64),
    }
}
fn stamp() -> Stamp {
    Stamp {
        size_bytes: 10,
        modified_ns: 100,
        fingerprint: "source-hash".into(),
        interpretation_version: mash_ingest::certificate::interpretation_version(Provider::Codex),
    }
}
fn start() -> Command {
    Command::StartScan {
        scan: "scan".into(),
        provider: Provider::Codex,
        interpretation_version: mash_ingest::certificate::interpretation_version(Provider::Codex),
        authoritative: true,
        cutoff_modified_ns: None,
        selection: mash_ingest::ingestion::Selection::Everything,
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_zero_interpretation_remains_unverified_after_unrelated_scan() {
    use mash_ingest::certificate::Completeness;
    let (store, source, target, dir) = fixture().await;
    ingest_source(&store, &source).await;
    sqlx::query("UPDATE mash.source_contributions SET interpretation_version=0,stamp=jsonb_set(stamp,'{interpretation_version}','0') WHERE group_id=$1 AND node_id=$2")
        .bind(&source.group_id).bind(&source.node_id).execute(&store.pool).await.unwrap();
    sqlx::query("UPDATE mash.machines SET head=jsonb_set(head,'{source_silver,completeness}','\"unverified\"') WHERE group_id=$1 AND node_id=$2")
        .bind(&source.group_id).bind(&source.node_id).execute(&store.pool).await.unwrap();
    let path = dir.path().join("source.ndjson");
    let manifest = store.export_archive(&source, &path).await.unwrap();
    store
        .import_archive(
            &target,
            &protocol::Import {
                operation_id: "restore".into(),
                digest: manifest.digest,
            },
            &path,
        )
        .await
        .unwrap();
    assert_eq!(
        store
            .head(&target)
            .await
            .unwrap()
            .unwrap()
            .source_coverage
            .unwrap()
            .completeness,
        Completeness::Unverified
    );
    for (index, command) in [
        Command::StartScan {
            scan: "unrelated".into(),
            provider: Provider::ClaudeCode,
            interpretation_version: mash_ingest::certificate::interpretation_version(
                Provider::ClaudeCode,
            ),
            authoritative: true,
            cutoff_modified_ns: None,
            selection: mash_ingest::ingestion::Selection::Everything,
        },
        Command::FinishScan {
            scan: "unrelated".into(),
            complete: true,
        },
    ]
    .into_iter()
    .enumerate()
    {
        store
            .ingest(
                &target,
                &Upload::new("new-installation".into(), index as u64 + 1, command).unwrap(),
            )
            .await
            .unwrap();
    }
    assert_eq!(
        store
            .head(&target)
            .await
            .unwrap()
            .unwrap()
            .source_coverage
            .unwrap()
            .completeness,
        Completeness::Unverified
    );
    let retained:i32=sqlx::query_scalar("SELECT interpretation_version FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2").bind(&target.group_id).bind(&target.node_id).fetch_one(&store.pool).await.unwrap();
    assert_eq!(retained, 0);
    let mut invalid_stamp = stamp();
    invalid_stamp.interpretation_version = 0;
    let invalid = Upload::new(
        "new-installation".into(),
        3,
        Command::ObserveSource {
            scan: "unrelated".into(),
            source: contribution(),
            stamp: invalid_stamp,
        },
    );
    assert!(invalid.is_err());
    clean(&store, &target).await;
}

#[expect(
    clippy::too_many_lines,
    reason = "one source's whole upload, command by command"
)]
async fn ingest_source(store: &HistoryStore, identity: &Identity) {
    let bytes = b"A retained attachment";
    let digest = blake3::hash(bytes).to_hex().to_string();
    let metadata = attachments::Metadata {
        id: digest.clone(),
        name: "note.txt".into(),
        media_type: "text/plain".into(),
        availability: attachments::Availability::Retained,
        bytes: Some(bytes.len() as u64),
        digest: Some(digest),
        redacted: true,
    };
    let message = NormalizedMessage {
        source: None,
        id: "original-message".into(),
        ordinal: 0,
        role: Role::User,
        context: MessageContext::Root,
        content: "Keep the original contribution".into(),
        dialogue_text: None,
        created_at: Some(1000),
        attachments: vec![attachments::Source::Retained {
            metadata: metadata.clone(),
        }],
        tools: Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    };
    let commands = [
        start(),
        Command::BeginSource {
            base: None,
            scan: "scan".into(),
            attempt: "source".into(),
            source: contribution(),
            stamp: stamp(),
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
                enrichment: mash_ingest::enrichment::Evidence {
                    version: 1,
                    title: None,
                    project: None,
                    repository: None,
                    timestamps: Some(mash_ingest::enrichment::Timestamps {
                        created_at: None,
                        updated_at: None,
                    }),
                },
            }),
        },
        Command::AppendAttachment {
            attempt: "source".into(),
            metadata,
            data: STANDARD.encode(bytes),
        },
        Command::AppendLineage {
            attempt: "source".into(),
            parents: [("parent-only".into(), None)].into(),
        },
        Command::AppendMessages {
            attempt: "source".into(),
            offset: 0,
            messages: vec![message],
        },
        Command::CommitSource {
            attempt: "source".into(),
            messages: 1,
        },
        Command::RejectSource {
            scan: "scan".into(),
            source: Source {
                key: "b".repeat(64),
                ..contribution()
            },
            stamp: stamp(),
        },
        Command::FinishScan {
            scan: "scan".into(),
            complete: true,
        },
    ];
    for (index, command) in commands.into_iter().enumerate() {
        store
            .ingest(
                identity,
                &Upload::new("original-installation".into(), index as u64 + 1, command).unwrap(),
            )
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO mash.tombstones(group_id,node_id,provider,chat_id,forgotten_at) VALUES($1,$2,'codex','forgotten-chat',1000)")
        .bind(&identity.group_id).bind(&identity.node_id).execute(&store.pool).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_source_contributions_attachments_and_coverage_round_trip() {
    let (store, source, target, dir) = fixture().await;
    ingest_source(&store, &source).await;
    let path = dir.path().join("source.ndjson");
    let manifest = store.export_archive(&source, &path).await.unwrap();
    let request = protocol::Import {
        operation_id: "restore".into(),
        digest: manifest.digest,
    };
    store
        .import_archive(&target, &request, &path)
        .await
        .unwrap();
    let roundtrip = dir.path().join("target.ndjson");
    store.export_archive(&target, &roundtrip).await.unwrap();
    let original = tokio::fs::read_to_string(path).await.unwrap();
    let restored = tokio::fs::read_to_string(roundtrip).await.unwrap();
    let body = |text: &str| {
        text.lines()
            .skip(1)
            .filter(|line| !line.starts_with("{\"type\":\"end\""))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(body(&original), body(&restored));
    let coverage = store
        .head(&target)
        .await
        .unwrap()
        .unwrap()
        .source_coverage
        .unwrap();
    assert_eq!(
        coverage.completeness,
        mash_ingest::certificate::Completeness::Incomplete
    );
    assert_eq!(coverage.rejected_sources, 1);
    store
        .ingest(
            &target,
            &Upload::new("new-installation".into(), 1, start()).unwrap(),
        )
        .await
        .unwrap();
    store
        .ingest(
            &target,
            &Upload::new(
                "new-installation".into(),
                2,
                Command::ObserveSource {
                    scan: "scan".into(),
                    source: contribution(),
                    stamp: stamp(),
                },
            )
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(store.counts(&target).await.unwrap().messages, 1);
    clean(&store, &target).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_import_racing_first_upload_preserves_admitted_work() {
    let (store, source, target, dir) = fixture().await;
    populate(&store, &source).await;
    let path = dir.path().join("source.ndjson");
    let manifest = store.export_archive(&source, &path).await.unwrap();
    let request = protocol::Import {
        operation_id: "restore".into(),
        digest: manifest.digest,
    };
    let first = Upload::new("new-installation".into(), 1, start()).unwrap();
    let (import, upload) = tokio::join!(
        store.import_archive(&target, &request, &path),
        store.ingest(&target, &first)
    );
    upload.unwrap();
    let messages = store.counts(&target).await.unwrap().messages;
    if let Ok(receipt) = import {
        assert_eq!(messages, 2);
        assert_eq!(
            store
                .import_archive(&target, &request, &path)
                .await
                .unwrap(),
            receipt
        );
    } else {
        assert_eq!(messages, 0);
        assert!(
            store
                .import_archive(&target, &request, &path)
                .await
                .is_err()
        );
    }
    let sequence: i64 = sqlx::query_scalar(
        "SELECT ingestion_sequence FROM mash.machines WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&target.group_id)
    .bind(&target.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(sequence, 1);
    clean(&store, &target).await;
}

/// An archive carries each agent's deciding scan: the latest of everything,
/// incomplete when a narrower scan since did not finish what it chose.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_carries_the_scan_that_decides_coverage() {
    use mash_ingest::{certificate::Completeness, ingestion::Selection};
    let (store, source, target, dir) = fixture().await;
    let narrow = |scan: &str| Command::StartScan {
        scan: scan.into(),
        provider: Provider::Codex,
        interpretation_version: mash_ingest::certificate::interpretation_version(Provider::Codex),
        authoritative: false,
        cutoff_modified_ns: None,
        selection: Selection::Sessions,
    };
    let finish = |scan: &str, complete| Command::FinishScan {
        scan: scan.into(),
        complete,
    };
    for (index, command) in [
        start(),
        finish("scan", true),
        narrow("saved"),
        finish("saved", false),
        narrow("saved-again"),
        finish("saved-again", true),
    ]
    .into_iter()
    .enumerate()
    {
        store
            .ingest(
                &source,
                &Upload::new("instance".into(), index as u64 + 1, command).unwrap(),
            )
            .await
            .unwrap();
    }
    let completeness = |identity: &Identity| {
        let store = store.clone();
        let identity = identity.clone();
        async move {
            store
                .head(&identity)
                .await
                .unwrap()
                .unwrap()
                .source_coverage
                .unwrap()
                .completeness
        }
    };
    assert_eq!(completeness(&source).await, Completeness::Incomplete);
    let path = dir.path().join("source.ndjson");
    let manifest = store.export_archive(&source, &path).await.unwrap();
    let scans: Vec<serde_json::Value> = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|frame| frame["type"] == "scan")
        .collect();
    assert_eq!(scans.len(), 1, "{scans:?}");
    assert_eq!(scans[0]["complete"], false, "{scans:?}");
    store
        .import_archive(
            &target,
            &protocol::Import {
                operation_id: "restore".into(),
                digest: manifest.digest,
            },
            &path,
        )
        .await
        .unwrap();
    assert_eq!(completeness(&target).await, Completeness::Incomplete);
    clean(&store, &target).await;
}
