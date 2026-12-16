use super::*;
use crate::{
    history::{
        replace_chat,
        tests::{chat, message},
        token,
    },
    provider::Provider,
    role::Role,
};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one corpus checks provider, time, machine and authenticated group boundaries"
)]
async fn postgres_coverage_preserves_scoped_counts_bounds_empty_chats_and_group_isolation() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let first = Identity {
        group_id: token().unwrap(),
        node_id: "first".into(),
        generation: String::new(),
        dimensions: 384,
    };
    let second = Identity {
        node_id: "second".into(),
        ..first.clone()
    };
    let foreign = Identity {
        group_id: token().unwrap(),
        ..first.clone()
    };
    for identity in [&first, &second, &foreign] {
        store.admit(identity).await.unwrap();
        let mut transaction = store.write(identity).await.unwrap();
        let mut undated = message("undated", 2, Role::User);
        undated.created_at = None;
        replace_chat(
            &mut transaction,
            identity,
            &chat(),
            &[
                message("first", 0, Role::User),
                message("second", 1, Role::Assistant),
                undated,
            ],
        )
        .await
        .unwrap();
        let mut empty = chat();
        empty.id = "empty".into();
        replace_chat(&mut transaction, identity, &empty, &[])
            .await
            .unwrap();
        let mut other = chat();
        other.id = "other-provider".into();
        other.provider = Provider::ClaudeCode;
        let mut row = message("claude", 0, Role::User);
        row.chat_id = other.id.clone();
        row.created_at = Some(9000);
        replace_chat(&mut transaction, identity, &other, &[row])
            .await
            .unwrap();
        super::super::ingestion::head::commit(&mut transaction, identity, 1, true)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
    }
    let mut request = coverage::Request::default();
    let all = store.coverage(&first, &request).await.unwrap();
    assert_eq!(
        all.iter()
            .map(|row| row.node_id.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_eq!((all[0].retained.chats, all[0].retained.messages), (3, 4));
    assert_eq!(
        (
            all[0].retained.earliest_message_at,
            all[0].retained.latest_message_at
        ),
        (Some(1000), Some(9000))
    );
    assert!(all[0].source_coverage.is_some());
    request.provider = vec![Provider::Codex];
    request.node = vec!["second".into()];
    let scoped = store.coverage(&first, &request).await.unwrap();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].node_id, "second");
    assert_eq!(
        (scoped[0].retained.chats, scoped[0].retained.messages),
        (2, 3)
    );
    request.after = Some(1);
    request.before = Some(2);
    let dated = store.coverage(&first, &request).await.unwrap();
    assert_eq!(
        (dated[0].retained.chats, dated[0].retained.messages),
        (1, 1)
    );
    assert_eq!(
        (
            dated[0].retained.earliest_message_at,
            dated[0].retained.latest_message_at
        ),
        (Some(1000), Some(1000))
    );
    request.after = Some(3);
    request.before = Some(4);
    let empty = store.coverage(&first, &request).await.unwrap();
    assert_eq!(
        (empty[0].retained.chats, empty[0].retained.messages),
        (0, 0)
    );
    assert_eq!(empty[0].retained.earliest_message_at, None);
    request.node = vec!["absent".into()];
    assert!(store.coverage(&first, &request).await.unwrap().is_empty());
    request.after = Some(5);
    assert!(store.coverage(&first, &request).await.is_err());
    for identity in [&first, &second, &foreign] {
        store.retire(identity).await.unwrap();
    }
}
