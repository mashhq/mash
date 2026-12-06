use super::super::*;
use futures_util::{FutureExt, future::join_all};
use mash_silver::{
    NormalizedMessage,
    enrichment::{Evidence, Timestamps},
    ingestion::{Chat, Command, Receipt, Source, Stamp, Upload},
};
use sqlx::{AssertSqlSafe, PgConnection};
use std::panic::AssertUnwindSafe;
use tokio::task::JoinHandle;

mod crowded;
mod retries;

const FIRST_GATE: i64 = 81_001;
const SECOND_GATE: i64 = 81_002;

fn upload(sequence: u64, command: Command) -> Upload {
    Upload::new("installation".into(), sequence, command).unwrap()
}

async fn stage(store: &HistoryStore, identity: &Identity) -> Upload {
    stage_at(store, identity, None).await
}

async fn stage_at(store: &HistoryStore, identity: &Identity, created_at: Option<i64>) -> Upload {
    let provider = crate::provider::Provider::Codex;
    let version = mash_silver::certificate::INTERPRETATION_VERSION;
    let row = super::message("message", 0, crate::role::Role::User);
    let commands = [
        Command::StartScan {
            scan: "scan".into(),
            provider,
            interpretation_version: version,
            authoritative: true,
            cutoff_modified_ns: None,
        },
        Command::BeginSource {
            scan: "scan".into(),
            attempt: "attempt".into(),
            source: Source {
                provider,
                key: "a".repeat(64),
            },
            stamp: Stamp {
                size_bytes: 10,
                modified_ns: 100,
                fingerprint: "source".into(),
                interpretation_version: version,
            },
            chat: Box::new(Chat {
                id: "chat".into(),
                source_session: None,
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
        },
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![NormalizedMessage {
                id: row.id,
                ordinal: row.ordinal,
                role: row.role,
                context: row.context,
                content: identity.node_id.clone(),
                dialogue_text: None,
                created_at: created_at.or(row.created_at),
                attachments: Vec::new(),
                tools: row.tools,
            }],
        },
    ];
    for (index, command) in commands.into_iter().enumerate() {
        store
            .ingest(identity, &upload(index as u64 + 1, command))
            .await
            .unwrap();
    }
    upload(
        4,
        Command::CommitSource {
            attempt: "attempt".into(),
            messages: 1,
        },
    )
}

async fn release(connection: &mut PgConnection, key: i64) {
    let unlocked: bool = sqlx::query_scalar("SELECT pg_advisory_unlock($1)")
        .bind(key)
        .fetch_one(connection)
        .await
        .unwrap();
    assert!(unlocked);
}

async fn wait_for_gates(pool: &PgPool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_locks WHERE database=(
                 SELECT oid FROM pg_database WHERE datname=current_database())
                 AND locktype='advisory' AND classid=0
                 AND objid IN (81001,81002) AND NOT granted",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("both native commits must reach the post-chat-write barrier");
}

async fn wait_for_creator(pool: &PgPool, first: &JoinHandle<Result<Receipt, AppError>>) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            // A future implementation may avoid the FK DDL wait entirely.
            // Otherwise observe the actual lock before releasing the peer.
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_locks
                 WHERE relation='mash.chats'::regclass
                 AND mode='ShareRowExclusiveLock' AND NOT granted)",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if waiting || first.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("first chunk creator must reach its FK lock or finish");
}

async fn assert_original_chunk_absent(store: &HistoryStore) {
    let existing: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM timescaledb_information.chunks
         WHERE hypertable_schema='mash' AND hypertable_name='message_analytics'
           AND range_start_integer<=1000 AND range_end_integer>1000)",
    )
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert!(
        !existing,
        "the two-writer case must create its own new chunk"
    );
}

async fn concurrent_commits(store: &HistoryStore, identities: &[Identity; 2]) {
    assert_original_chunk_absent(store).await;
    let commits = [
        stage(store, &identities[0]).await,
        stage(store, &identities[1]).await,
    ];
    let mut gate = store.pool.acquire().await.unwrap();
    for key in [FIRST_GATE, SECOND_GATE] {
        sqlx::query("SELECT pg_advisory_lock($1)")
            .bind(key)
            .execute(&mut *gate)
            .await
            .unwrap();
    }
    // This trigger exists only in this test's fresh database. It coordinates
    // native ingestion after both transactions have modified chats, without
    // adding a production hook or changing their transaction boundaries.
    sqlx::raw_sql(
        "CREATE FUNCTION mash.test_chunk_gate() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
           PERFORM pg_advisory_xact_lock(CASE NEW.node_id
             WHEN 'first' THEN 81001::bigint ELSE 81002::bigint END);
           RETURN NEW;
         END $$;
         CREATE TRIGGER test_chunk_gate AFTER INSERT ON mash.chats
         FOR EACH ROW EXECUTE FUNCTION mash.test_chunk_gate()",
    )
    .execute(&store.pool)
    .await
    .unwrap();
    let mut tasks: Vec<_> = identities
        .iter()
        .cloned()
        .zip(commits.iter().cloned())
        .map(|(identity, commit)| {
            let store = store.clone();
            tokio::spawn(async move { store.ingest(&identity, &commit).await })
        })
        .collect();
    let outcome = AssertUnwindSafe(async {
        wait_for_gates(&store.pool).await;
        release(&mut gate, FIRST_GATE).await;
        wait_for_creator(&store.pool, &tasks[0]).await;
        release(&mut gate, SECOND_GATE).await;
    })
    .catch_unwind()
    .await;
    // Release all locks even if barrier assertions fail, before joining or
    // cancelling tasks and allowing the outer database fixture to be removed.
    sqlx::query("SELECT pg_advisory_unlock_all()")
        .execute(&mut *gate)
        .await
        .unwrap();
    drop(gate);
    let results = tokio::time::timeout(Duration::from_secs(30), join_all(&mut tasks)).await;
    if results.is_err() {
        for task in &tasks {
            task.abort();
        }
        let _ = join_all(tasks).await;
    }
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
    for ((identity, commit), receipt) in identities.iter().zip(&commits).zip(
        results
            .expect("native ingestion must complete")
            .into_iter()
            .map(Result::unwrap),
    ) {
        let receipt = receipt.expect("independent first-chunk commits must both succeed");
        assert_eq!(receipt.history_revision, 1);
        assert_eq!(store.ingest(identity, commit).await.unwrap(), receipt);
        assert_eq!(
            store.chat_messages(identity, "chat").await.unwrap()[0].content,
            identity.node_id
        );
        super::hypercore::assert_projection(store, identity).await;
    }
    store.forget(&identities[0], "chat").await.unwrap();
    assert!(
        store
            .chat_messages(&identities[0], "chat")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .chat_messages(&identities[1], "chat")
            .await
            .unwrap()
            .len(),
        1
    );
    for identity in identities {
        super::hypercore::assert_projection(store, identity).await;
    }
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_hypercore_first_chunk_concurrent_machine_commits_preserve_receipts() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let options = connection_options(&url).unwrap();
    let admin_options =
        connection_options(&std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or(url.clone()))
            .unwrap();
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(admin_options.clone())
        .await
        .unwrap();
    let name = format!("mash_chunk_{}", &token().unwrap()[..24]);
    let owner: String = sqlx::query_scalar("SELECT quote_ident($1)")
        .bind(options.get_username())
        .fetch_one(&admin)
        .await
        .unwrap();
    sqlx::query(AssertSqlSafe(format!(
        "CREATE DATABASE {name} OWNER {owner}"
    )))
    .execute(&admin)
    .await
    .unwrap();
    let administrator = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(admin_options.database(&name))
        .await
        .unwrap();
    let mut isolated_url = reqwest::Url::parse(&url).unwrap();
    isolated_url.set_path(&name);
    let outcome = AssertUnwindSafe(async {
        super::hypercore_migrations::install(&administrator, options.get_username()).await;
        let store = HistoryStore::open(isolated_url.as_str()).await.unwrap();
        let identities = ["first", "second"].map(|node| Identity {
            group_id: "chunk-race".into(),
            node_id: node.into(),
            generation: String::new(),
            dimensions: 384,
        });
        for identity in &identities {
            store.admit(identity).await.unwrap();
        }
        let chunks: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM timescaledb_information.chunks
             WHERE hypertable_schema='mash' AND hypertable_name='message_analytics'",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(chunks, 0, "fresh database must exercise chunk creation");
        crowded::commits(&store).await;
        let result = AssertUnwindSafe(concurrent_commits(&store, &identities))
            .catch_unwind()
            .await;
        let boundaries = if result.is_ok() {
            AssertUnwindSafe(retries::assert_retry_boundaries(&store))
                .catch_unwind()
                .await
        } else {
            Ok(())
        };
        store.pool.close().await;
        if let Err(panic) = result {
            std::panic::resume_unwind(panic);
        }
        if let Err(panic) = boundaries {
            std::panic::resume_unwind(panic);
        }
    })
    .catch_unwind()
    .await;
    administrator.close().await;
    sqlx::query(AssertSqlSafe(format!("DROP DATABASE {name} WITH (FORCE)")))
        .execute(&admin)
        .await
        .unwrap();
    admin.close().await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}
