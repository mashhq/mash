//! Usage recording against a forget in flight: the machine lock no longer
//! orders them, because an insert's foreign-key check does not wait for it,
//! so recording takes the group lock a forget holds before inserting.
use super::{chat, event, events, machine, remove, store, write_chat};
use crate::history::token;
use std::time::Duration;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_usage_recorded_during_a_forget_drops_the_forgotten_chat() {
    let store = store().await;
    let group = token().unwrap();
    let identity = machine(&store, &group, "node").await;
    write_chat(&store, &identity, "chat").await;
    // A forget of the chat, part way: it holds the machine and group locks
    // and has written the tombstone, but not yet deleted the usage events
    // naming the chat.
    let mut forgetting = store.write(&identity).await.unwrap();
    crate::history::projects::lookup::lock(&mut forgetting, &group)
        .await
        .unwrap();
    sqlx::query("INSERT INTO mash.tombstones(group_id,node_id,provider,chat_id,forgotten_at) VALUES($1,$2,'codex','chat',1)")
        .bind(&group)
        .bind(&identity.node_id)
        .execute(&mut *forgetting)
        .await
        .unwrap();
    let naming = [event(&identity, 1000, vec![chat("node", "chat", 0)])];
    let recording = store.record_usage(&naming);
    tokio::pin!(recording);
    assert!(
        tokio::time::timeout(Duration::from_millis(500), recording.as_mut())
            .await
            .is_err(),
        "usage was recorded while a forget held its group"
    );
    forgetting.commit().await.unwrap();
    let kept = tokio::time::timeout(Duration::from_secs(30), recording)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kept, 0);
    assert_eq!(events(&store, &group).await, []);
    remove(&store, &group).await;
}
