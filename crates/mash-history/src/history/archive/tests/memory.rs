use super::*;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_rejects_missing_memory_evidence_and_dangling_receipts_atomically() {
    let (store, source, target, dir) = fixture().await;
    populate(&store, &source).await;
    let path = dir.path().join("source.ndjson");
    store.export_archive(&source, &path).await.unwrap();
    let original = tokio::fs::read_to_string(path).await.unwrap();
    for remove_evidence in [true, false] {
        let path = dir.path().join(format!("invalid-{remove_evidence}.ndjson"));
        let mut writer =
            super::super::format::Writer::new(tokio::fs::File::create(&path).await.unwrap());
        for line in original.lines() {
            let mut frame: super::super::format::Frame = serde_json::from_str(line).unwrap();
            match &mut frame {
                super::super::format::Frame::End { .. } => continue,
                super::super::format::Frame::Memory {
                    row: records::transfer::Row::Evidence { .. },
                } if remove_evidence => continue,
                super::super::format::Frame::Memory {
                    row: records::transfer::Row::Operation { result, .. },
                } if !remove_evidence => result.record_id = "missing-record".into(),
                _ => {}
            }
            writer.write(&frame).await.unwrap();
        }
        let manifest = writer.finish().await.unwrap();
        assert!(
            store
                .import_archive(
                    &target,
                    &protocol::Import {
                        operation_id: "restore".into(),
                        digest: manifest.digest
                    },
                    &path
                )
                .await
                .is_err()
        );
        assert_eq!(store.counts(&target).await.unwrap().messages, 0);
        assert!(store.head(&target).await.unwrap().is_none());
    }
    clean(&store, &target).await;
}

async fn mutate(
    store: &HistoryStore,
    identity: &Identity,
    operation: &str,
    change: records::Change,
) -> records::Receipt {
    store
        .mutate_record(
            identity,
            &records::Mutation {
                operation_id: operation.into(),
                change,
            },
        )
        .await
        .unwrap()
}

async fn memory_history(store: &HistoryStore, identity: &Identity, create: &records::Mutation) {
    let records::Change::Create { body, evidence, .. } = &create.change else {
        panic!("fixture create")
    };
    let original = store.mutate_record(identity, create).await.unwrap();
    let mut revised = body.clone();
    revised.statement = "Preserve history and provenance".into();
    let revised = mutate(
        store,
        identity,
        "revise",
        records::Change::Revise {
            scope: None,
            expected: records::Expected {
                id: original.record_id,
                revision: 1,
            },
            body: revised,
            evidence: evidence.clone(),
        },
    )
    .await;
    let expected = records::Expected {
        id: revised.record_id,
        revision: 2,
    };
    mutate(
        store,
        identity,
        "confirm",
        records::Change::Confirm {
            expected: expected.clone(),
            evidence: evidence.clone(),
        },
    )
    .await;
    let mut second = body.clone();
    second.statement = "Keep stable citations".into();
    let second = mutate(
        store,
        identity,
        "second",
        records::Change::Create {
            scope: Scope::Personal,
            body: second,
            evidence: evidence.clone(),
            on_duplicate: records::DuplicatePolicy::Report,
        },
    )
    .await;
    mutate(
        store,
        identity,
        "link",
        records::Change::Link {
            expected,
            target: records::Expected {
                id: second.record_id,
                revision: 1,
            },
            relation: records::AssertionRelation::Supports,
        },
    )
    .await;
    let mut forgotten = body.clone();
    forgotten.statement = "This note will be forgotten".into();
    let forgotten = mutate(
        store,
        identity,
        "third",
        records::Change::Create {
            scope: Scope::Personal,
            body: forgotten,
            evidence: evidence.clone(),
            on_duplicate: records::DuplicatePolicy::Report,
        },
    )
    .await;
    mutate(
        store,
        identity,
        "forget",
        records::Change::Forget {
            expected: records::Expected {
                id: forgotten.record_id,
                revision: 1,
            },
        },
    )
    .await;
    checkpoint(store, identity).await;
}

async fn checkpoint(store: &HistoryStore, identity: &Identity) {
    let inspection = records::extraction::Inspect {
        scope: Scope::Personal,
        chat_id: "chat".into(),
    };
    let state = store
        .extraction_checkpoint(identity, &inspection)
        .await
        .unwrap();
    store
        .extract_records(
            identity,
            &records::extraction::Request {
                operation_id: "extract".into(),
                scope: Scope::Personal,
                chat_id: "chat".into(),
                source_fingerprint: state.source_fingerprint,
                records: vec![],
            },
        )
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_archive_all_memory_revisions_links_confirmations_and_checkpoints_round_trip() {
    let (store, source, target, dir) = fixture().await;
    let create = populate(&store, &source).await;
    memory_history(&store, &source, &create).await;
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
    let restored = dir.path().join("restored.ndjson");
    store.export_archive(&target, &restored).await.unwrap();
    let original = tokio::fs::read_to_string(path).await.unwrap();
    let restored = tokio::fs::read_to_string(restored).await.unwrap();
    let rows = |text: &str| {
        text.lines()
            .filter(|line| line.starts_with("{\"type\":\"memory\""))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(rows(&original), rows(&restored));
    assert!(rows(&restored).len() > 15);
    let state = store
        .extraction_checkpoint(
            &target,
            &records::extraction::Inspect {
                scope: Scope::Personal,
                chat_id: "chat".into(),
            },
        )
        .await
        .unwrap();
    assert!(state.up_to_date);
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM mash.records WHERE group_id=$1 AND node_id=$2 AND scope=$3 AND NOT forgotten").bind(&target.group_id).bind(&target.node_id).bind(records::encode(&Scope::Personal).unwrap()).fetch_one(&store.pool).await.unwrap();
    assert_eq!(count, 2);
    clean(&store, &target).await;
}
