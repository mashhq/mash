use super::*;
use crate::history::{
    analytics, replace_chat,
    tests::{chat, message},
};
use crate::role::Role;
use crate::tools::Activity;
use mash_model::references::Relation;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB"]
async fn postgres_references_upgrade_derives_stored_messages_without_native_reread() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap();
    crate::history::tests::scratch::Scratch::run("references_upgrade", &url, &admin, async |scratch| {
        let earlier = sqlx::migrate::Migrator::with_migrations(crate::history::MIGRATIONS.iter().filter(|m| m.version <= 37).cloned().collect());
        let writer = scratch.writer(37, 1).await;
        crate::history::migrate(&writer, &earlier).await.unwrap();
        sqlx::raw_sql("INSERT INTO mash.machines(group_id,node_id,instance,record_owner) VALUES('old','node','instance','owner');
            INSERT INTO mash.chats(group_id,node_id,id,provider,repository,project) VALUES('old','node','chat','codex','example/atlas'::bytea,'/work/atlas'::bytea);
            INSERT INTO mash.messages(group_id,node_id,id,chat_id,ordinal,role,dialogue_characters,has_dialogue,projection_present) VALUES('old','node','m','chat',0,'user',14,true,true);
            INSERT INTO mash.message_payloads(group_id,node_id,id,content,projection) VALUES('old','node','m','commit abc1234'::bytea,'commit abc1234'::bytea);")
            .execute(&writer).await.unwrap();
        writer.close().await;
        let upgraded = HistoryStore::open(&scratch.url).await.unwrap();
        let identity = crate::history::node_identity("old", "node");
        let matches = upgraded.reference_matches(&identity, &Filter::new(Kind::Commit, "abc1234").unwrap()).await.unwrap();
        assert_eq!(matches["chat"][0].message_id, "m");
        assert_eq!(count(&upgraded, &identity).await, 1);
        upgraded.pool.close().await;
    }).await;
}

/// One chat's references come back in its order, bounded, and a chat the
/// machine does not have is none rather than empty.
async fn lists_one_chat(store: &HistoryStore, identity: &Identity, chat: &str) {
    let listed = store
        .chat_references(identity, chat, 10)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|row| row.message_id == "evidence"));
    let first = store.chat_references(identity, chat, 1).await.unwrap();
    assert_eq!(first.map(|rows| rows.len()), Some(1));
    let missing = store.chat_references(identity, "no-such-chat", 10).await;
    assert!(missing.unwrap().is_none());
}

fn query(sql: &str) -> analytics::Query {
    analytics::Query {
        sql: sql.into(),
        nodes: None,
        selection: None,
        parameters: BTreeMap::new(),
        limits: analytics::Limits::default(),
    }
}

async fn count(store: &HistoryStore, identity: &Identity) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM mash.chat_references WHERE group_id=$1")
        .bind(&identity.group_id)
        .fetch_one(&store.pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
async fn postgres_references_are_atomic_scoped_rebuilt_backfilled_and_forgotten() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&url, &reader)
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "references");
    store.admit(&identity).await.unwrap();
    let mut chat = chat();
    chat.repository = Some("Example/Atlas".into());
    chat.project = Some("/work/atlas".into());
    let mut message = message("evidence", 0, Role::User);
    message.content = "commit abc1234 https://github.com/example/atlas/pull/42".into();
    message.projection.clone_from(&message.content);
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat, &[message.clone()])
        .await
        .unwrap();
    transaction.rollback().await.unwrap();
    assert_eq!(count(&store, &identity).await, 0);
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat, &[message.clone()])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(count(&store, &identity).await, 2);
    lists_one_chat(&store, &identity, &chat.id).await;
    let filter = Filter::new(Kind::Commit, "ABC1234").unwrap();
    let matches = store.reference_matches(&identity, &filter).await.unwrap();
    assert_eq!(matches["chat"][0].relation, Relation::Mentioned);
    let allowed = [identity.node_id.clone()];
    let result = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT kind,relation FROM references ORDER BY kind"),
        )
        .await
        .unwrap();
    assert_eq!(result.rows.len(), 2);
    let other = crate::history::node_identity("other-group", &identity.node_id);
    assert_eq!(
        store
            .analyze(&other, &allowed, &query("SELECT * FROM references"))
            .await
            .unwrap()
            .rows,
        Vec::<Vec<analytics::Scalar>>::new()
    );
    let mut selection = query("SELECT * FROM references");
    selection.selection = Some(analytics::QueryScope {
        start: Some(2000),
        ..Default::default()
    });
    assert_eq!(
        store
            .analyze(&identity, &allowed, &selection)
            .await
            .unwrap()
            .rows,
        Vec::<Vec<analytics::Scalar>>::new()
    );

    // Simulate a pre-38 chat after the SQL migration: startup resumes it once.
    sqlx::query("DELETE FROM mash.chat_references WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE mash.chats SET references_version=0 WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
    let reopened = HistoryStore::open(&url).await.unwrap();
    assert_eq!(count(&reopened, &identity).await, 2);
    backfill(&reopened).await.unwrap();
    assert_eq!(count(&reopened, &identity).await, 2);

    message.content = "no identifiers".into();
    message.projection.clone_from(&message.content);
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat, &[message.clone()])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(count(&store, &identity).await, 0);
    message.content = "commit abc1234".into();
    message.projection.clone_from(&message.content);
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat, &[message])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(count(&store, &identity).await, 1);
    store.forget(&identity, "chat").await.unwrap();
    assert_eq!(count(&store, &identity).await, 0);
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn postgres_references_import_rederives_and_file_suffixes_are_literal() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let source = crate::history::node_identity(&crate::history::token().unwrap(), "source");
    let target = crate::history::node_identity(&source.group_id, "target");
    store.admit(&source).await.unwrap();
    store.admit(&target).await.unwrap();
    let mut chat = chat();
    chat.provider = crate::provider::Provider::ClaudeCode;
    chat.repository = Some("example/atlas".into());
    chat.project = Some("/work/atlas".into());
    let mut message = message("edit", 0, Role::Assistant);
    message.content = "tool call".into();
    message.projection.clear();
    message.tools = Activity::call(
        Some("Edit"),
        Some("edit"),
        Some(&serde_json::json!({"file_path":"/work/atlas/src/a_b%.rs"})),
    );
    let mut transaction = store.write(&source).await.unwrap();
    replace_chat(&mut transaction, &source, &chat, &[message])
        .await
        .unwrap();
    crate::history::ingestion::head::commit(&mut transaction, &source, 1, true)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    for path in ["a_b%.rs", "src/a_b%.rs"] {
        let rows = store
            .reference_matches(&source, &Filter::new(Kind::File, path).unwrap())
            .await
            .unwrap();
        assert_eq!(rows["chat"][0].relation, Relation::Edited);
    }
    let wrong = store
        .reference_matches(&source, &Filter::new(Kind::File, "b%.rs").unwrap())
        .await
        .unwrap();
    assert_eq!(wrong.len(), 0);
    sqlx::query("UPDATE mash.chat_references SET key='derived-only-sentinel' WHERE group_id=$1")
        .bind(&source.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let archive = directory.path().join("history.ndjson");
    let exported = store.export_archive(&source, &archive).await.unwrap();
    let text = tokio::fs::read_to_string(&archive).await.unwrap();
    assert!(!text.contains("derived-only-sentinel"));
    store
        .import_archive(
            &target,
            &crate::shared::protocol::archive::Import {
                operation_id: "restore".into(),
                digest: exported.digest,
            },
            &archive,
        )
        .await
        .unwrap();
    let rows = store
        .reference_matches(&target, &Filter::new(Kind::File, "a_b%.rs").unwrap())
        .await
        .unwrap();
    assert_eq!(rows["chat"][0].message_id, "edit");
    store.retire(&source).await.unwrap();
    assert_eq!(count(&store, &target).await, 1);
    store.retire(&target).await.unwrap();
    assert_eq!(count(&store, &target).await, 0);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn postgres_references_place_paths_in_checkouts_other_chats_recorded() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "places");
    store.admit(&identity).await.unwrap();
    // A chat started in the main checkout records the repository's folder.
    let mut main = chat();
    main.id = "main".into();
    main.repository = Some("https://github.com/example/atlas.git".into());
    main.project = Some("/work/atlas".into());
    let mut opening = message("opening", 0, Role::User);
    opening.chat_id = "main".into();
    // Another chat, started elsewhere, edits a file in that checkout.
    let mut elsewhere = chat();
    elsewhere.id = "elsewhere".into();
    elsewhere.provider = crate::provider::Provider::ClaudeCode;
    elsewhere.project = Some("/home/sam".into());
    let mut edit = message("edit", 0, Role::Assistant);
    edit.chat_id = "elsewhere".into();
    edit.content = "tool call".into();
    edit.projection.clear();
    edit.tools = Activity::call(
        Some("Edit"),
        Some("edit"),
        Some(&serde_json::json!({"file_path":"/work/atlas/src/reads.rs"})),
    );
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &main, &[opening])
        .await
        .unwrap();
    replace_chat(&mut transaction, &identity, &elsewhere, &[edit])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let rows = store
        .reference_matches(&identity, &Filter::new(Kind::File, "src/reads.rs").unwrap())
        .await
        .unwrap();
    let found = &rows["elsewhere"][0];
    assert_eq!(
        (found.repository.as_str(), found.key.as_str()),
        ("github.com/example/atlas", "src/reads.rs")
    );
    store.retire(&identity).await.unwrap();
}
