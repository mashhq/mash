use super::super::*;
use futures_util::FutureExt;
use sqlx::{AssertSqlSafe, migrate::Migrator};
use std::panic::AssertUnwindSafe;

const INDEX: &str = include_str!("../../../migrations/20_chat_parent_index.sql");

fn identity(node: &str) -> Identity {
    Identity {
        group_id: token().unwrap(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    }
}

async fn parent_index(pool: &PgPool) -> Option<String> {
    sqlx::query_scalar(
        "SELECT indexdef FROM pg_indexes WHERE schemaname='mash' AND indexname='chats_parent'",
    )
    .fetch_optional(pool)
    .await
    .unwrap()
}

async fn listing(store: &HistoryStore, identity: &Identity) -> serde_json::Value {
    serde_json::to_value(store.catalog(identity).await.unwrap()).unwrap()
}

/// The listing statement is quadratic when the subagent count scans all chats
/// for each listed chat. One machine here has 3,000 chats, 300 of them parents.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_chat_listing_counts_subagents_through_the_parent_index() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = identity("listing");
    store.admit(&identity).await.unwrap();
    sqlx::query(
        "INSERT INTO mash.chats(group_id,node_id,id,provider,subagent,parent_chat_id)
         SELECT $1,$2,'chat-'||lpad(n::text,4,'0'),'codex',
                CASE WHEN n%10<>0 THEN json_build_object('parent_chat_id',parent) END,
                CASE WHEN n%10<>0 THEN parent END
         FROM generate_series(0,2999) n,
              LATERAL (SELECT 'chat-'||lpad((n-n%10)::text,4,'0') AS parent) p",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&store.pool)
    .await
    .unwrap();
    sqlx::query("ANALYZE mash.chats")
        .execute(&store.pool)
        .await
        .unwrap();
    let plan: Vec<String> = sqlx::query_scalar(AssertSqlSafe(format!(
        "EXPLAIN (COSTS OFF) {}",
        catalog::CATALOG
    )))
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_all(&store.pool)
    .await
    .unwrap();
    // The one outer read of this machine's chats may scan. The count inside it
    // runs once per chat and must not.
    let counts = plan
        .iter()
        .filter(|line| line.contains(" on chats child"))
        .collect::<Vec<_>>();
    assert!(
        counts.len() == 1 && counts[0].contains("Scan using chats_parent"),
        "{plan:#?}"
    );
    let chats = store.catalog(&identity).await.unwrap();
    assert_eq!(chats.len(), 3000);
    for (position, chat) in chats.iter().enumerate() {
        assert_eq!(chat.chat_id, format!("chat-{position:04}"));
        assert_eq!(chat.subagents, if position % 10 == 0 { 9 } else { 0 });
        let parent = chat
            .metadata
            .subagent
            .as_ref()
            .and_then(|subagent| subagent.parent_chat_id.clone());
        let expected =
            (position % 10 != 0).then(|| format!("chat-{:04}", position - position % 10));
        assert_eq!(parent, expected);
    }
    store.retire(&identity).await.unwrap();
}

async fn upgrade(old: &HistoryStore, identity: &Identity, url: &str) {
    let chats = old.catalog(identity).await.unwrap();
    assert_eq!((chats[0].chat_id.as_str(), chats[0].subagents), ("chat", 1));
    let marker = chats[1].metadata.subagent.as_ref().unwrap();
    assert_eq!(marker.parent_chat_id.as_deref(), Some("chat"));
    assert_eq!(marker.parent_title.as_deref(), Some("A chat"));
    let before = listing(old, identity).await;

    // A failed attempt leaves schema 19 exactly as it was.
    let mut migration = old.pool.begin().await.unwrap();
    sqlx::raw_sql(INDEX).execute(&mut *migration).await.unwrap();
    assert!(
        sqlx::query("SELECT 1/0")
            .execute(&mut *migration)
            .await
            .is_err()
    );
    migration.rollback().await.unwrap();
    assert_eq!(parent_index(&old.pool).await, None);
    assert_eq!(listing(old, identity).await, before);
    let mut retained = old.pool.acquire().await.unwrap();
    old.check_in(identity).await.unwrap();

    let current = HistoryStore::open(url).await.unwrap();
    let version: i64 = sqlx::query_scalar("SELECT max(version) FROM public._sqlx_migrations")
        .fetch_one(&current.pool)
        .await
        .unwrap();
    assert_eq!(version, schema_version());
    let definition = parent_index(&current.pool).await.unwrap();
    assert!(
        definition.contains("(group_id, node_id, parent_chat_id)")
            && definition.contains("WHERE (parent_chat_id IS NOT NULL)"),
        "{definition}"
    );
    assert_eq!(listing(&current, identity).await, before);

    // The schema-19 connection reads as before and can no longer write.
    let error = sqlx::query("UPDATE mash.machines SET revision=revision+1 WHERE group_id='absent'")
        .execute(&mut *retained)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("MSH01")
    );
    drop(retained);
    assert_eq!(listing(old, identity).await, before);

    // The current build writes through the replaced guard and keeps the index
    // in step, and a repeated start changes nothing.
    let mut sibling = super::chat();
    sibling.id = "sibling".into();
    sibling.subagent = Some(mash_silver::subagent::Subagent {
        parent_chat_id: Some("chat".into()),
        label: None,
        role: None,
        depth: Some(1),
        finished: None,
        spawn_call_id: None,
    });
    let mut writer = current.write(identity).await.unwrap();
    replace_chat(&mut writer, identity, &sibling, &[])
        .await
        .unwrap();
    writer.commit().await.unwrap();
    assert_eq!(listing(&current, identity).await[0]["subagents"], 2);
    migrate(&current.pool, &MIGRATIONS).await.unwrap();
    current.retire(identity).await.unwrap();
    current.pool.close().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_chat_parent_index_migration_preserves_listing_and_fences_schema19_writers() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let options = connection_options(&url).unwrap();
    let admin_url = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
    let admin_options = connection_options(&admin_url).unwrap();
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(admin_options.clone())
        .await
        .unwrap();
    let name = format!("mash_parent_{}", &token().unwrap()[..24]);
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
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .after_connect(|connection, _| {
            Box::pin(async move {
                sqlx::query("SET mash.writer_schema='19'")
                    .execute(connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(options.clone().database(&name))
        .await
        .unwrap();
    let mut current_url = reqwest::Url::parse(&url).unwrap();
    current_url.set_path(&name);
    let outcome = AssertUnwindSafe(async {
        super::hypercore_migrations::install(&administrator, options.get_username()).await;
        let previous = Migrator::with_migrations(
            MIGRATIONS
                .iter()
                .filter(|migration| migration.version <= 19)
                .cloned()
                .collect(),
        );
        migrate(&pool, &previous).await.unwrap();
        let old = HistoryStore {
            pool: pool.clone(),
            analytics_pool: None,
        };
        let identity = identity("node");
        old.admit(&identity).await.unwrap();
        let mut child = super::chat();
        child.id = "child".into();
        child.subagent = Some(mash_silver::subagent::Subagent {
            parent_chat_id: Some("chat".into()),
            label: Some("Inspect parser".into()),
            role: None,
            depth: Some(1),
            finished: Some(true),
            spawn_call_id: None,
        });
        let mut reply = super::message("reply", 0, crate::role::Role::User);
        reply.chat_id.clone_from(&child.id);
        let mut writer = old.write(&identity).await.unwrap();
        replace_chat(
            &mut writer,
            &identity,
            &super::chat(),
            &[super::message("prompt", 0, crate::role::Role::User)],
        )
        .await
        .unwrap();
        replace_chat(&mut writer, &identity, &child, &[reply])
            .await
            .unwrap();
        writer.commit().await.unwrap();
        upgrade(&old, &identity, current_url.as_str()).await;
    })
    .catch_unwind()
    .await;
    pool.close().await;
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
