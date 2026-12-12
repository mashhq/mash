//! Schema 29 upgrades the previous schema in place: every record revision
//! gains the full-text key its writers would have given it, nothing else
//! stored changes, and the previous release's writers are fenced. An
//! interrupted upgrade leaves the previous schema as it was.
use super::super::*;
use super::scratch::Scratch;
use super::start_upgrade::{code, ledger, urls, writer};

/// A database at schema 28 holding a record with a rationale and two quotes,
/// one of them with its credential masked for display, and a bare revision.
async fn schema_28(scratch: &Scratch) -> PgPool {
    let pool = writer(scratch, 28).await;
    let earlier = sqlx::migrate::Migrator::with_migrations(
        MIGRATIONS
            .iter()
            .filter(|migration| migration.version <= 28)
            .cloned()
            .collect(),
    );
    migrate(&pool, &earlier).await.unwrap();
    sqlx::raw_sql(
        "INSERT INTO mash.machines(group_id,node_id,instance,record_owner)
             VALUES('upgrade','node','instance','owner');
         INSERT INTO mash.records(group_id,node_id,id,owner,kind,scope,display_scope,revision)
             VALUES('upgrade','node','full','owner','note','{\"kind\":\"personal\"}','{\"kind\":\"personal\"}',1),
                   ('upgrade','node','bare','owner','note','{\"kind\":\"personal\"}','{\"kind\":\"personal\"}',1);
         INSERT INTO mash.record_revisions(group_id,node_id,record_id,revision,body,display_body,recorded_at,statement_lower)
             VALUES('upgrade','node','full',1,'{}','{\"statement\":\"Deploy from app/core.rs\",\"rationale\":\"The bastion is audited\"}',1000,'deploy'::bytea),
                   ('upgrade','node','bare',1,'{}','{}',2000,'bare'::bytea);
         INSERT INTO mash.record_evidence(group_id,node_id,record_id,revision,position,chat_id,message_id,fingerprint,quote,display_quote)
             VALUES('upgrade','node','full',1,1,'chat','second','f','with zq9secret'::bytea,'with [masked]'),
                   ('upgrade','node','full',1,0,'chat','first','f','use the bastion'::bytea,'use the bastion');",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool
}

async fn revisions(scratch: &Scratch, column: &str) -> serde_json::Value {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT jsonb_object_agg(record_id,{column} ORDER BY record_id) FROM mash.record_revisions v"
    )))
    .fetch_one(&scratch.administrator)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_schema_29_gives_every_record_revision_its_search_key() {
    let (url, admin) = urls();
    Scratch::run("mash_search_upgrade", &url, &admin, async |scratch| {
        let earlier = schema_28(scratch).await;
        let before = revisions(scratch, "to_jsonb(v)").await;
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert!(ledger(scratch).await.contains(&(29, true)));
        assert_eq!(revisions(scratch, "to_jsonb(v)-'search_text'-'moved_from'").await, before);
        let keys = revisions(scratch, "search_text::text").await;
        assert_eq!(
            keys,
            serde_json::json!({
                "bare": "",
                "full": "'app':3A 'audited':9B 'bastion':7B,12C 'core':4A 'deploy':1A 'from':2A 'is':8B 'masked':14C 'rs':5A 'the':6B,11C 'use':10C 'with':13C",
            })
        );
        // The writers' own expression gives the same key, so renewing changes nothing.
        let identity = Identity {
            group_id: "upgrade".into(),
            node_id: "node".into(),
            generation: String::new(),
            dimensions: 384,
        };
        let mut transaction = store.write(&identity).await.unwrap();
        for id in ["bare", "full"] {
            crate::history::records::renew_search_key(&mut transaction, &identity, id, 1)
                .await
                .unwrap();
        }
        transaction.commit().await.unwrap();
        assert_eq!(revisions(scratch, "search_text::text").await, keys);
        let indexed: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM pg_indexes WHERE schemaname='mash' AND indexname='record_revisions_search')",
        )
        .fetch_one(&scratch.administrator)
        .await
        .unwrap();
        assert!(indexed);

        // The previous release's writers are fenced; reading is not.
        let error = sqlx::query("UPDATE mash.machines SET record_revision=record_revision+1")
            .execute(&earlier)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("MSH01"));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.record_revisions")
            .fetch_one(&earlier)
            .await
            .unwrap();
        assert_eq!(count, 2);
        earlier.close().await;
        store.pool.close().await;
    })
    .await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_interrupted_schema_29_upgrade_leaves_the_previous_schema_unchanged() {
    let (url, admin) = urls();
    Scratch::run("mash_search_interrupted", &url, &admin, async |scratch| {
        let earlier = schema_28(scratch).await;
        // The upgrade's index fails after it replaced the writer guard, added
        // the column and filled it.
        sqlx::query("CREATE TABLE mash.record_revisions_search()")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let before = scratch.snapshot().await;
        let rows = revisions(scratch, "to_jsonb(v)").await;
        let ledger_before = ledger(scratch).await;
        let error = HistoryStore::open(&scratch.url).await.err().unwrap();
        assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
        assert_eq!(scratch.snapshot().await, before);
        assert_eq!(revisions(scratch, "to_jsonb(v)").await, rows);
        assert_eq!(ledger(scratch).await, ledger_before);
        // Schema 28's writers still write, so nothing was half applied.
        sqlx::query("UPDATE mash.machines SET record_revision=record_revision+1")
            .execute(&earlier)
            .await
            .unwrap();
        earlier.close().await;

        sqlx::query("DROP TABLE mash.record_revisions_search")
            .execute(&scratch.administrator)
            .await
            .unwrap();
        let store = HistoryStore::open(&scratch.url).await.unwrap();
        assert!(ledger(scratch).await.contains(&(29, true)));
        store.pool.close().await;
    })
    .await;
}
