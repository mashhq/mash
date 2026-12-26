use super::tests::{begin, message, start, upload};
use super::{HistoryStore, Identity};
use crate::{message_context::MessageContext, provider::Provider, role::Role};
use mash_ingest::ingestion::Command;

async fn fixture(node: &str) -> (HistoryStore, Identity) {
    let store = HistoryStore::for_test().await.unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    (store, identity)
}

async fn apply(store: &HistoryStore, identity: &Identity, sequence: &mut u64, command: Command) {
    *sequence += 1;
    let receipt = store
        .ingest(identity, &upload(*sequence, command))
        .await
        .unwrap();
    assert_eq!(receipt.outcome, mash_ingest::ingestion::Outcome::Applied);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_ingestion_large_source_spools_canonical_payloads() {
    let (store, identity) = fixture("large-source").await;
    let mut sequence = 0;
    apply(&store, &identity, &mut sequence, start("scan")).await;
    apply(&store, &identity, &mut sequence, begin("scan", "attempt")).await;
    let messages = (0..4)
        .map(|index| {
            let mut row = message(&"x".repeat(5 * 1024 * 1024));
            row.id = format!("message-{index}");
            row.ordinal = index;
            row.context = MessageContext::Linear;
            row.dialogue_text = Some(format!("visible {index}"));
            row
        })
        .collect();
    apply(
        &store,
        &identity,
        &mut sequence,
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages,
        },
    )
    .await;
    apply(
        &store,
        &identity,
        &mut sequence,
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: 4,
        },
    )
    .await;
    let(count,bytes,visible):(i64,i64,i64)=sqlx::query_as("SELECT count(*),sum(octet_length(content))::bigint,sum(octet_length(projection))::bigint FROM mash.message_details WHERE group_id=$1")
        .bind(&identity.group_id).fetch_one(&store.pool).await.unwrap();
    assert_eq!((count, bytes, visible), (4, 20 * 1024 * 1024, 36));
    assert_eq!(
        store
            .search_messages(&identity, "chat")
            .await
            .unwrap()
            .len(),
        4
    );
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

fn claude_begin(attempt: &str, key: char) -> Command {
    let mut command = begin("scan", attempt);
    if let Command::BeginSource { source, .. } = &mut command {
        source.provider = Provider::ClaudeCode;
        source.key = key.to_string().repeat(64);
    }
    command
}

async fn stage_claude(
    store: &HistoryStore,
    identity: &Identity,
    sequence: &mut u64,
    attempt: &str,
    key: char,
    text: &str,
) {
    apply(store, identity, sequence, claude_begin(attempt, key)).await;
    let parents = mash_ingest::claude::Lineage::from([
        ("root".into(), None),
        ("child".into(), Some("root".into())),
        ("parent-only".into(), None),
    ]);
    apply(
        store,
        identity,
        sequence,
        Command::AppendLineage {
            attempt: attempt.into(),
            parents,
        },
    )
    .await;
    let mut root = message("prompt");
    root.id = "root".into();
    let mut child = message(text);
    child.id = "child".into();
    child.ordinal = 1;
    child.role = Role::Assistant;
    child.context = MessageContext::Parent { id: "root".into() };
    child.created_at = Some(2000);
    apply(
        store,
        identity,
        sequence,
        Command::AppendMessages {
            attempt: attempt.into(),
            offset: 0,
            messages: vec![root, child],
        },
    )
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one multi-source sequence verifies version precedence, ancestry and atomic conflict rejection"
)]
async fn postgres_ingestion_claude_current_reading_replaces_old_copy_and_rejects_conflict() {
    let (store, identity) = fixture("claude").await;
    let mut sequence = 0;
    let mut scan = start("scan");
    if let Command::StartScan { provider, .. } = &mut scan {
        *provider = Provider::ClaudeCode;
    }
    apply(&store, &identity, &mut sequence, scan).await;
    stage_claude(
        &store,
        &identity,
        &mut sequence,
        "old",
        'a',
        "earlier reading",
    )
    .await;
    apply(
        &store,
        &identity,
        &mut sequence,
        Command::CommitSource {
            attempt: "old".into(),
            messages: 2,
        },
    )
    .await;
    // Represents a contribution committed by the previous parser release.
    sqlx::query("UPDATE mash.source_contributions SET interpretation_version=$2 WHERE group_id=$1")
        .bind(&identity.group_id)
        .bind(i64::from(
            mash_ingest::certificate::interpretation_version(Provider::ClaudeCode) - 1,
        ))
        .execute(&store.pool)
        .await
        .unwrap();
    stage_claude(
        &store,
        &identity,
        &mut sequence,
        "new",
        'b',
        "current reading",
    )
    .await;
    apply(
        &store,
        &identity,
        &mut sequence,
        Command::CommitSource {
            attempt: "new".into(),
            messages: 2,
        },
    )
    .await;
    let rows = store.chat_messages(&identity, "chat").await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].content, "current reading");
    assert_eq!(
        rows[1].context,
        MessageContext::Parent { id: "root".into() }
    );
    let parents: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.source_lineage WHERE group_id=$1 AND message_id='parent-only'",
    )
    .bind(&identity.group_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(parents, 2);
    stage_claude(
        &store,
        &identity,
        &mut sequence,
        "conflict",
        'c',
        "conflicting current reading",
    )
    .await;
    let command = upload(
        sequence + 1,
        Command::CommitSource {
            attempt: "conflict".into(),
            messages: 2,
        },
    );
    // Interrupt after accepting the rejection but before the encompassing
    // transaction commits. Reopening must still expose the previous state.
    let before = store.head(&identity).await.unwrap().unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    let (interrupted, _) = super::accept(&mut transaction, &identity, &command)
        .await
        .unwrap();
    assert!(matches!(
        interrupted.outcome,
        mash_ingest::ingestion::Outcome::Rejected { .. }
    ));
    transaction.rollback().await.unwrap();
    assert_eq!(
        store.head(&identity).await.unwrap().unwrap().revision,
        before.revision
    );
    let receipt = store.ingest(&identity, &command).await.unwrap();
    assert!(matches!(
        receipt.outcome,
        mash_ingest::ingestion::Outcome::Rejected { .. }
    ));
    assert_eq!(
        receipt.history_revision,
        u64::try_from(before.revision).unwrap()
    );
    sequence += 1;
    let reopened = store.reopen_for_test().await.unwrap();
    assert_eq!(reopened.ingest(&identity, &command).await.unwrap(), receipt);
    let changed = upload(
        sequence,
        Command::CommitSource {
            attempt: "conflict".into(),
            messages: 1,
        },
    );
    assert!(reopened.ingest(&identity, &changed).await.is_err());
    assert_eq!(
        store.chat_messages(&identity, "chat").await.unwrap()[1].content,
        "current reading"
    );
    let staged: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.ingestion_attempts WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(staged, 0);
    assert_eq!(
        store
            .head(&identity)
            .await
            .unwrap()
            .unwrap()
            .source_coverage
            .unwrap()
            .rejected_sources,
        1
    );
    stage_claude(
        &store,
        &identity,
        &mut sequence,
        "repaired",
        'c',
        "current reading",
    )
    .await;
    apply(
        &store,
        &identity,
        &mut sequence,
        Command::CommitSource {
            attempt: "repaired".into(),
            messages: 2,
        },
    )
    .await;
    assert_eq!(
        store
            .head(&identity)
            .await
            .unwrap()
            .unwrap()
            .source_coverage
            .unwrap()
            .rejected_sources,
        0
    );
    assert_eq!(
        store.chat_messages(&identity, "chat").await.unwrap()[1].content,
        "current reading"
    );
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

/// One `ObserveSources` keeps every source it names through a complete scan,
/// as single observations would; a batch naming a source whose contribution
/// differs is refused whole, leaving none of its sources seen.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one authoritative scan sequence checks the largest batch and its rollback"
)]
async fn postgres_ingestion_observation_batch_keeps_sources_or_refuses_whole() {
    use mash_ingest::ingestion::{Observation, Source, Stamp};
    let (store, identity) = fixture("observation-batch").await;
    let observed = |key: usize, size| Observation {
        source: Source {
            provider: Provider::Codex,
            key: format!("{key:064x}"),
        },
        stamp: Stamp {
            size_bytes: size,
            modified_ns: 100,
            fingerprint: "source".into(),
            interpretation_version: mash_ingest::certificate::interpretation_version(
                Provider::Codex,
            ),
        },
    };
    let limit = mash_ingest::ingestion::MAX_OBSERVATIONS;
    let sources: Vec<_> = (0..limit).map(|key| observed(key, 10)).collect();
    let mut sequence = 0;
    apply(&store, &identity, &mut sequence, start("first")).await;
    for kept in &sources[..2] {
        apply(
            &store,
            &identity,
            &mut sequence,
            Command::RemoveSource {
                scan: "first".into(),
                source: kept.source.clone(),
                stamp: kept.stamp.clone(),
            },
        )
        .await;
    }
    let finish = |scan: &str| Command::FinishScan {
        scan: scan.into(),
        complete: true,
    };
    apply(&store, &identity, &mut sequence, finish("first")).await;
    // Seed the rest directly to exercise the protocol's largest batch
    // without measuring a separate upload for each fixture source.
    let stamp = &sources[0].stamp;
    let keys: Vec<_> = sources[2..]
        .iter()
        .map(|row| row.source.key.as_str())
        .collect();
    sqlx::query("INSERT INTO mash.source_contributions(group_id,node_id,provider,source_key,stamp,modified_ns,interpretation_version)
                 SELECT $1,$2,'codex',key,$3,$4,$5 FROM unnest($6::text[]) AS keys(key)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(sqlx::types::Json(stamp))
        .bind(stamp.modified_ns).bind(i64::from(stamp.interpretation_version)).bind(keys)
        .execute(&store.pool).await.unwrap();
    apply(&store, &identity, &mut sequence, start("second")).await;
    let batch = |scan: &str, sources: Vec<Observation>| Command::ObserveSources {
        scan: scan.into(),
        sources,
    };
    apply(
        &store,
        &identity,
        &mut sequence,
        Command::RejectSource {
            scan: "second".into(),
            source: sources[0].source.clone(),
            stamp: sources[0].stamp.clone(),
        },
    )
    .await;
    apply(
        &store,
        &identity,
        &mut sequence,
        batch("second", sources.clone()),
    )
    .await;
    apply(&store, &identity, &mut sequence, finish("second")).await;
    let count = |query: &'static str| {
        let store = &store;
        let group = identity.group_id.clone();
        async move {
            sqlx::query_scalar::<_, i64>(query)
                .bind(group)
                .fetch_one(&store.pool)
                .await
                .unwrap()
        }
    };
    let contributions = "SELECT count(*) FROM mash.source_contributions WHERE group_id=$1";
    assert_eq!(count(contributions).await, i64::try_from(limit).unwrap());
    assert_eq!(
        count("SELECT count(*) FROM mash.source_rejections WHERE group_id=$1").await,
        0
    );

    apply(&store, &identity, &mut sequence, start("third")).await;
    let mut changed = sources;
    changed[limit - 1] = observed(limit - 1, 21);
    let changed = batch("third", changed);
    sequence += 1;
    assert!(
        store
            .ingest(&identity, &upload(sequence, changed))
            .await
            .is_err()
    );
    let seen = "SELECT count(*) FROM mash.scan_sources WHERE group_id=$1 AND scan_id='third'";
    assert_eq!(count(seen).await, 0);
    assert_eq!(count(contributions).await, i64::try_from(limit).unwrap());
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}
