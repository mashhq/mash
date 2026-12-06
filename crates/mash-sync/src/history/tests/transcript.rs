use super::*;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_pages_preserve_exact_ids_and_omission_counts() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "pages".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    writing::replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[
            message("a", 0, Role::User),
            message("b", 1, Role::Assistant),
            message("c", 2, Role::User),
        ],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    for (offset, expected, before, after) in [
        (0, vec!["a", "b"], 0, 1),
        (2, vec!["c"], 2, 0),
        (3, vec![], 3, 0),
    ] {
        let page = store.page(&identity, "chat", offset, 2).await.unwrap();
        assert_eq!(
            page.messages
                .iter()
                .map(|message| message.id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        let window = page.chat.unwrap();
        assert_eq!(
            (
                window.message_count,
                window.omitted_before,
                window.omitted_after
            ),
            (3, before, after)
        );
    }
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_transactions_scope_and_derive_turns() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").expect("disposable PostgreSQL URL");
    let store = HistoryStore::open(&url).await.unwrap();
    let group = crate::history::token().unwrap();
    let identity = Identity {
        group_id: group,
        node_id: "one".into(),
        generation: String::new(),
        dimensions: 384,
    };
    let other = Identity {
        node_id: "two".into(),
        ..identity.clone()
    };
    store.admit(&identity).await.unwrap();
    store.admit(&other).await.unwrap();
    let messages = vec![
        message("prompt", 0, Role::User),
        message("answer", 1, Role::Assistant),
    ];
    let mut transaction = store.write(&identity).await.unwrap();
    writing::replace_chat(&mut transaction, &identity, &chat(), &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert_eq!(store.counts(&identity).await.unwrap().messages, 2);
    assert_eq!(store.counts(&other).await.unwrap().messages, 0);
    let ids = ["prompt".into(), "answer".into(), "missing".into()];
    let facts = store.search_facts(&identity, &ids).await.unwrap();
    assert_eq!(facts.len(), 2);
    assert_eq!(facts["prompt"].chat.chat_id, "chat");
    assert_eq!(
        facts["prompt"].chat.metadata.title.as_deref(),
        Some("A chat")
    );
    assert!(facts["prompt"].turn_id.is_some());
    assert_eq!(facts["prompt"].turn_id, facts["answer"].turn_id);
    assert_eq!(facts["prompt"].fingerprint, facts["answer"].fingerprint);
    assert!(store.search_facts(&other, &ids).await.unwrap().is_empty());
    let catalogue = store.catalog(&identity).await.unwrap();
    assert_eq!(catalogue.len(), 1);
    assert_eq!(catalogue[0].first_message_id.as_deref(), Some("prompt"));
    assert_transcript_windows(&store, &identity, &other).await;
    assert_eq!(
        store.chat_messages(&identity, "chat").await.unwrap()[0].content,
        "content prompt"
    );
    let turns: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.turns WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(turns, 1);
    let mut transaction = store.write(&identity).await.unwrap();
    let mut invalid = message("orphan", 0, Role::User);
    invalid.context = MessageContext::Parent {
        id: "missing".into(),
    };
    assert!(
        writing::replace_chat(&mut transaction, &identity, &chat(), &[invalid])
            .await
            .is_err()
    );
    transaction.rollback().await.unwrap();
    assert_eq!(store.counts(&identity).await.unwrap().messages, 2);
    store.retire(&identity).await.unwrap();
    assert_eq!(store.counts(&identity).await.unwrap().messages, 0);
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

async fn assert_transcript_windows(store: &HistoryStore, identity: &Identity, other: &Identity) {
    let page = store.page(identity, "chat", 1, 10).await.unwrap();
    assert_eq!(page.messages.len(), 1);
    let window = page.chat.unwrap();
    assert_eq!(
        (
            window.message_count,
            window.omitted_before,
            window.omitted_after
        ),
        (2, 1, 0)
    );
    let first = store.page(identity, "chat", 0, 1).await.unwrap();
    assert_eq!(first.chat.unwrap().omitted_after, 1);
    let exhausted = store.page(identity, "chat", 2, 10).await.unwrap();
    assert!(exhausted.messages.is_empty());
    let window = exhausted.chat.unwrap();
    assert_eq!(
        (
            window.message_count,
            window.omitted_before,
            window.omitted_after
        ),
        (2, 2, 0)
    );
    assert!(
        store
            .page(other, "chat", 0, 10)
            .await
            .unwrap()
            .chat
            .is_none()
    );
    assert_eq!(
        store
            .view(identity, "prompt", 1, false)
            .await
            .unwrap()
            .messages
            .len(),
        2
    );
    assert!(
        store
            .view(other, "prompt", 1, false)
            .await
            .unwrap()
            .messages
            .is_empty()
    );
}
