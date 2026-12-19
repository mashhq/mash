use super::{HistoryStore, Identity, SEARCH_WINDOW_BYTES};
use crate::history::{replace_chat, tests};
use crate::{message_context::MessageContext, role::Role};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn search_chat_window_preserves_scope_order_empty_chats_and_byte_budget() {
    let store = HistoryStore::for_test().await.unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "search-window".into(),
        generation: String::new(),
        dimensions: 384,
    };
    let other = Identity {
        node_id: "elsewhere".into(),
        ..identity.clone()
    };
    for machine in [&identity, &other] {
        store.admit(machine).await.unwrap();
        let mut transaction = store.write(machine).await.unwrap();
        let chat = tests::chat();
        let mut reply = tests::message("reply", 1, Role::Assistant);
        reply.context = MessageContext::Parent {
            id: "prompt".into(),
        };
        let mut prompt = tests::message("prompt", 0, Role::User);
        prompt.projection = machine.node_id.clone();
        replace_chat(&mut transaction, machine, &chat, &[prompt, reply])
            .await
            .unwrap();
        let mut empty = chat;
        empty.id = "another".into();
        replace_chat(&mut transaction, machine, &empty, &[])
            .await
            .unwrap();
        transaction.commit().await.unwrap();
    }

    let ids = ["chat".into(), "another".into()];
    let chats = store.search_chat_window(&identity, &ids).await.unwrap();
    assert_eq!(chats.len(), 2);
    assert_eq!(chats[0].0.id, "chat");
    assert_eq!(chats[0].1.len(), 2);
    assert_eq!(chats[0].1[0].projection, identity.node_id);
    assert_eq!(chats[0].1[1].context.parent(), Some("prompt"));
    assert_eq!(chats[1].0.id, "another");
    assert!(chats[1].1.is_empty());
    let replay = store.search_messages(&identity, "chat").await.unwrap();
    assert_eq!(replay.len(), 2);
    assert_eq!(replay[0].projection, identity.node_id);
    assert_eq!(replay[1].context.parent(), Some("prompt"));

    let bytes = i32::try_from(SEARCH_WINDOW_BYTES + 1).unwrap();
    sqlx::query(
        "UPDATE mash.message_payloads SET projection=convert_to(repeat('x', $3), 'UTF8')
         WHERE group_id=$1 AND node_id=$2 AND id='prompt'",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(bytes)
    .execute(&store.pool)
    .await
    .unwrap();
    let chats = store.search_chat_window(&identity, &ids).await.unwrap();
    assert_eq!(chats.len(), 1);
    assert_eq!(
        chats[0].1[0].projection.len(),
        usize::try_from(bytes).unwrap()
    );
}
