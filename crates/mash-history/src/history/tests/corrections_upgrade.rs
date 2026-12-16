//! Schema 50 -> 51 makes who wrote an annotation part of its key, adds
//! chapter notes, topic facts and their sources, and the receipts of the
//! person's corrections, atomically, and keeps every annotation a model
//! wrote as it was.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{applied, ledger, urls, writer};

async fn earlier(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 50).await;
    let migrations = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 50)
            .cloned()
            .collect(),
    );
    migrate(&pool, &migrations).await.unwrap();
    sqlx::raw_sql("INSERT INTO mash.machines(group_id,node_id,instance,record_owner) VALUES('upgrade','node','instance','owner');
        INSERT INTO mash.chats(group_id,node_id,id,provider) VALUES('upgrade','node','chat','codex');
        INSERT INTO mash.chat_annotations(group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,prompt_digest,status,written_at)
            VALUES('upgrade','node','chat','chat_facets',1,'fixture/model','first','dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd','ok',1);
        INSERT INTO mash.chat_annotation_facts(group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,ordinal,facet,statement,message_id,quote)
            VALUES('upgrade','node','chat','chat_facets',1,'fixture/model','first',0,'friction','It failed twice.','m','failed')")
        .execute(&pool).await.unwrap();
    pool
}

const FACTS: &str = "SELECT to_jsonb(f)-'source'-'sources' FROM mash.chat_annotation_facts f";

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_schema_51_keys_annotations_by_their_writer() {
    let (url, admin) = urls();
    Scratch::run("corrections_upgrade", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        let annotation: serde_json::Value =
            sqlx::query_scalar("SELECT to_jsonb(a) FROM mash.chat_annotations a")
                .fetch_one(&earlier)
                .await
                .unwrap();
        let fact: serde_json::Value = sqlx::query_scalar(FACTS)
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
        let (moved, source): (serde_json::Value, String) = sqlx::query_as(
            "SELECT to_jsonb(f)-'source'-'sources',source FROM mash.chat_annotation_facts f",
        )
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!((moved, source.as_str()), (fact, "model"));
        // The person's row for the same content sits beside the model's.
        let mut connection = store.pool.acquire().await.unwrap();
        sqlx::query("INSERT INTO mash.chat_annotations(group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,prompt_digest,status,source,written_at)
                     SELECT group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,prompt_digest,status,'person',2 FROM mash.chat_annotations")
            .execute(&mut *connection)
            .await
            .unwrap();
        for (relation, granted) in [
            ("mash.annotation_operations", false),
            ("mash.chapter_notes", false),
            ("mash.chapter_note_items", false),
            ("mash_analytics_v1.chapter_notes", true),
            ("mash.chapter_summary_sentences", false),
            ("mash_analytics_v1.chat_summaries", true),
            ("mash_analytics_v1.annotations", true),
            ("mash_analytics_v1.annotation_facts", true),
        ] {
            let reads: bool = sqlx::query_scalar(
                "SELECT has_table_privilege('mash_analytics_reader',$1,'SELECT')",
            )
            .bind(relation)
            .fetch_one(&store.pool)
            .await
            .unwrap();
            assert_eq!(reads, granted, "{relation}");
        }
        assert!(
            sqlx::query("UPDATE mash.chats SET title=title")
                .execute(&earlier)
                .await
                .is_err()
        );
        drop(connection);
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_history_interrupted_schema_51_is_atomic_and_retryable() {
    let (url, admin) = urls();
    Scratch::run("corrections_interrupted", &url, &admin, async |scratch| {
        let earlier = earlier(scratch).await;
        // A table in the way fails the schema after its fence and its new
        // keys. None of those partial changes may survive.
        sqlx::query("CREATE TABLE mash.annotation_operations (conflict integer)")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        assert!(HistoryStore::open(&scratch.url).await.is_err());
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(ledger(scratch).await.last(), Some(&(50, true)));
        sqlx::query("UPDATE mash.chats SET title=title")
            .execute(&earlier)
            .await
            .unwrap();
        sqlx::query("DROP TABLE mash.annotation_operations")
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
