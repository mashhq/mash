//! Schema 51 -> 52 adds background annotation's state, the person's
//! exclusions and the marks of chats being sent, atomically; no annotation
//! or chat changes, and coverage reads an excluded chat's missing notes as
//! excluded.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, ledger, urls, writer};

async fn earlier(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 51).await;
    let migrations = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 51)
            .cloned()
            .collect(),
    );
    migrate(&pool, &migrations).await.unwrap();
    sqlx::raw_sql("INSERT INTO mash.machines(group_id,node_id,instance,record_owner) VALUES('upgrade','node','instance','owner');
        INSERT INTO mash.chats(group_id,node_id,id,provider,fingerprint) VALUES('upgrade','node','chat','codex','first');
        INSERT INTO mash.chat_annotations(group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,prompt_digest,status,written_at)
            VALUES('upgrade','node','chat','chat_facets',2,'fixture/model','first','dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd','ok',1)")
        .execute(&pool).await.unwrap();
    pool
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_schema_52_adds_background_annotation_state() {
    let (url, admin) = urls();
    Scratch::run("background_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        let annotation: serde_json::Value =
            sqlx::query_scalar("SELECT to_jsonb(a) FROM mash.chat_annotations a")
                .fetch_one(&earlier)
                .await
                .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        let kept: serde_json::Value =
            sqlx::query_scalar("SELECT to_jsonb(a) FROM mash.chat_annotations a")
                .fetch_one(&store.pool)
                .await
                .unwrap();
        assert_eq!(annotation, kept);
        for relation in [
            "mash.background_annotation",
            "mash.annotation_exclusions",
            "mash.annotation_inflight",
        ] {
            let reads: bool = sqlx::query_scalar(
                "SELECT has_table_privilege('mash_analytics_reader',$1,'SELECT')",
            )
            .bind(relation)
            .fetch_one(&store.pool)
            .await
            .unwrap();
            assert!(!reads, "{relation} is service state, not analytics");
        }
        // The excluded function answers for the chat, its agent and its
        // project alike, and nothing else.
        let excluded = |kind: &'static str, node: &'static str, value: &'static str| {
            let pool = store.pool.clone();
            async move {
                sqlx::query("DELETE FROM mash.annotation_exclusions")
                    .execute(&pool)
                    .await
                    .unwrap();
                sqlx::query("INSERT INTO mash.annotation_exclusions(group_id,kind,node_id,value,created_at) VALUES('upgrade',$1,$2,$3,1)")
                    .bind(kind)
                    .bind(node)
                    .bind(value)
                    .execute(&pool)
                    .await
                    .unwrap();
                sqlx::query_scalar::<_, bool>(
                    "SELECT mash.annotation_excluded(group_id,node_id,id,provider,repository,main_project,project) FROM mash.chats",
                )
                .fetch_one(&pool)
                .await
                .unwrap()
            }
        };
        assert!(excluded("chat", "node", "chat").await);
        assert!(excluded("agent", "", "codex").await);
        assert!(!excluded("agent", "", "claude-code").await);
        assert!(!excluded("chat", "other", "chat").await);
        assert!(!excluded("project", "", "repository:example").await);
        // A chat is never excluded on another machine, and a project or
        // agent never names one.
        assert!(
            sqlx::query("INSERT INTO mash.annotation_exclusions(group_id,kind,node_id,value,created_at) VALUES('upgrade','agent','node','codex',1)")
                .execute(&store.pool)
                .await
                .is_err()
        );
        // The previous build's writers are fenced off.
        assert!(
            sqlx::query("UPDATE mash.chats SET title=title")
                .execute(&earlier)
                .await
                .is_err()
        );
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_interrupted_schema_52_is_atomic_and_retryable() {
    let (url, admin) = urls();
    Scratch::run("background_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        sqlx::query("CREATE TABLE mash.annotation_inflight (conflict integer)")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        assert!(HistoryStore::open(&scratch.url).await.is_err());
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(ledger(scratch).await.last(), Some(&(51, true)));
        sqlx::query("UPDATE mash.chats SET title=title")
            .execute(&earlier)
            .await
            .unwrap();
        sqlx::query("DROP TABLE mash.annotation_inflight")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert_eq!(ledger(scratch).await, applied());
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}
