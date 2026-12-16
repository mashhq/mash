use super::super::*;
use sqlx::AssertSqlSafe;

fn identity(node: &str) -> Identity {
    Identity {
        group_id: token().unwrap(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    }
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
