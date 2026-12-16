use super::super::*;
use futures_util::{FutureExt, future::join_all};
use mash_ingest::{
    NormalizedMessage,
    enrichment::{Evidence, Timestamps},
    ingestion::{Chat, Command, Receipt, Source, Stamp, Upload},
};
use sqlx::PgConnection;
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
    let version = mash_ingest::certificate::interpretation_version(provider);
    let row = super::message("message", 0, crate::role::Role::User);
    let commands = [
        Command::StartScan {
            scan: "scan".into(),
            provider,
            interpretation_version: version,
            authoritative: true,
            cutoff_modified_ns: None,
            selection: mash_ingest::ingestion::Selection::Everything,
        },
        Command::BeginSource {
            base: None,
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
                delivery: None,
                id: "chat".into(),
                source_session: None,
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
        },
        Command::AppendMessages {
            attempt: "attempt".into(),
            offset: 0,
            messages: vec![NormalizedMessage {
                source: None,
                id: row.id,
                ordinal: row.ordinal,
                role: row.role,
                context: row.context,
                content: identity.node_id.clone(),
                dialogue_text: None,
                created_at: created_at.or(row.created_at),
                attachments: Vec::new(),
                tools: row.tools,
                origin: mash_model::message_origin::MessageOrigin::Person,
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

async fn wait_for_first_writer(pool: &PgPool, first: &JoinHandle<Result<Receipt, AppError>>) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            // A writer that must first create storage referencing mash.chats
            // waits here on its peer's chat write; observe that lock before
            // releasing the peer. A writer with nothing to create finishes.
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
    .expect("the first writer must reach its chat lock wait or finish");
}

async fn concurrent_commits(store: &HistoryStore, identities: &[Identity; 2]) {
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
        "CREATE FUNCTION mash.test_commit_gate() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
           PERFORM pg_advisory_xact_lock(CASE NEW.node_id
             WHEN 'first' THEN 81001::bigint ELSE 81002::bigint END);
           RETURN NEW;
         END $$;
         CREATE TRIGGER test_commit_gate AFTER INSERT ON mash.chats
         FOR EACH ROW EXECUTE FUNCTION mash.test_commit_gate()",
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
        wait_for_first_writer(&store.pool, &tasks[0]).await;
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
        let receipt = receipt.expect("independent machine commits must both succeed");
        assert_eq!(receipt.history_revision, 1);
        assert_eq!(store.ingest(identity, commit).await.unwrap(), receipt);
        assert_eq!(
            store.chat_messages(identity, "chat").await.unwrap()[0].content,
            identity.node_id
        );
        super::message_analytics::assert_projection(store, identity).await;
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
        super::message_analytics::assert_projection(store, identity).await;
    }
}

/// Ten machines commit together, two more commit through a barrier that
/// makes each hold its chat write while the other proceeds, and the replay
/// boundaries are then driven one by one.
pub(super) async fn scenario(store: &HistoryStore) {
    let identities = ["first", "second"].map(|node| Identity {
        group_id: "commit-race".into(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    });
    for identity in &identities {
        store.admit(identity).await.unwrap();
    }
    crowded::commits(store).await;
    concurrent_commits(store, &identities).await;
    retries::assert_retry_boundaries(store).await;
}

/// Run `body` against the current schema in a database nothing has written.
pub(super) async fn fresh(body: impl AsyncFnOnce(&HistoryStore)) {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let admin_url = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
    super::scratch::Scratch::run("mash_commits", &url, &admin_url, async |scratch| {
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        let outcome = AssertUnwindSafe(body(&store)).catch_unwind().await;
        store.pool.close().await;
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_concurrent_machine_commits_preserve_receipts_and_replay_deadlocks() {
    fresh(scenario).await;
}
