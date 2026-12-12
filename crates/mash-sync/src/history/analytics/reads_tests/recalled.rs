//! The records one chat's agent asked for or was given at its start, as
//! `list_records` with `recalled_in` answers them.
use super::{Read, save};
use crate::{
    history::{
        HistoryStore,
        analytics::memory_tests::{apply, codex_chat, expected, store},
    },
    records::{self, Change, Reads, Recalled},
    shared::server::Identity,
};

/// Each listed record's ID with its asked and injected counts, by ID.
async fn recalled(
    store: &HistoryStore,
    identity: &Identity,
    chat: &str,
    node: Option<&str>,
) -> Vec<(String, u64, u64)> {
    let list = records::List {
        reads: true,
        include_inactive: true,
        recalled_in: Some(Recalled {
            chat: chat.into(),
            node_id: node.map(Into::into),
        }),
        ..Default::default()
    };
    let page = store.list_records(identity, &list).await.unwrap();
    let mut found: Vec<(String, u64, u64)> = page
        .records
        .into_iter()
        .map(|record| {
            let reads = record.reads.unwrap_or_default();
            (record.id, reads.asked, reads.injected)
        })
        .collect();
    found.sort();
    found
}

#[expect(clippy::too_many_lines, reason = "one seeded log read from every side")]
#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_records_recalled_in_a_chat_tell_asked_from_given_at_its_start() {
    let (store, identity) = store().await;
    let group = identity.group_id.as_str();
    let laptop = Identity {
        node_id: "laptop".into(),
        ..identity.clone()
    };
    store.admit(&laptop).await.unwrap();
    // The laptop has a chat with the same ID: a different chat.
    codex_chat(&store, &laptop).await;
    // The Codex chat's agent session is recorded apart from its ID.
    sqlx::query(
        "UPDATE mash.chats SET source_session='codex-session' WHERE group_id=$1 AND node_id=$2 AND id='codex-chat'",
    )
    .bind(group)
    .bind(&identity.node_id)
    .execute(&store.pool)
    .await
    .unwrap();
    let both = save(&store, &identity, "Both", "message-0").await.record_id;
    let asked = save(&store, &identity, "Asked", "message-1")
        .await
        .record_id;
    let saved_elsewhere = save(&store, &laptop, "Elsewhere", "codex-0").await;
    let elsewhere = saved_elsewhere.record_id.clone();
    let other = save(&store, &identity, "Other", "message-2")
        .await
        .record_id;
    let (here, there) = ("analytics", "laptop");
    for event in [
        // Given at the chat's start: one record here, one the laptop saved.
        Read::injected(1_000)
            .from("codex-chat")
            .naming(here, &both)
            .naming(there, &elsewhere),
        // Asked for, by the chat's ID and by its agent's session.
        Read::asked("get_record", 2_000)
            .from("codex-chat")
            .naming(here, &asked),
        Read::asked("recall_records", 3_000)
            .from("codex-session")
            .naming(here, &both)
            .naming(here, &asked),
        // Not this chat's: another chat here, the laptop's chat with the
        // same ID, a read naming no chat, the dashboard and a failed read.
        Read::asked("recall_records", 4_000)
            .from("chat")
            .naming(here, &other),
        Read::asked("recall_records", 5_000)
            .on(there)
            .from("codex-chat")
            .naming(here, &other),
        Read::asked("list_records", 6_000).naming(here, &other),
        Read::asked("list_records", 7_000)
            .by(Some("dashboard"), None)
            .from("codex-chat")
            .naming(here, &other),
        Read {
            outcome: "error",
            ..Read::asked("get_record", 8_000)
                .from("codex-chat")
                .naming(here, &other)
        },
    ] {
        event.seed(&store, group).await;
    }
    let mut want = vec![
        (asked.clone(), 2, 0),
        (both.clone(), 1, 1),
        (elsewhere.clone(), 0, 1),
    ];
    want.sort();
    assert_eq!(recalled(&store, &identity, "codex-chat", None).await, want);
    // The chat's machine may be named, and the laptop's chat is its own.
    assert_eq!(
        recalled(&store, &identity, "codex-chat", Some(here)).await,
        want
    );
    assert_eq!(
        recalled(&store, &identity, "codex-chat", Some(there)).await,
        [(other.clone(), 1, 0)]
    );
    assert_eq!(recalled(&store, &laptop, "codex-chat", None).await.len(), 1);
    assert_eq!(
        recalled(&store, &identity, "chat", None).await,
        [(other.clone(), 1, 0)]
    );
    // Counts in a chat say since when the log holds reads.
    let list = records::List {
        reads: true,
        recalled_in: Some(Recalled {
            chat: "codex-chat".into(),
            node_id: None,
        }),
        ..Default::default()
    };
    let page = store.list_records(&identity, &list).await.unwrap();
    let reads = page.records.iter().find(|record| record.id == both);
    assert_eq!(
        reads.and_then(|record| record.reads.clone()),
        Some(Reads {
            asked: 1,
            injected: 1,
            last_asked_at: Some(3_000),
            last_injected_at: Some(1_000),
            agents: vec!["codex".into()],
            recording: None,
            since: Some(1_000),
        })
    );
    // A request that does not name a chat is the request older services accept.
    let plain = serde_json::to_value(records::List::default()).unwrap();
    assert_eq!(plain.get("recalled_in"), None);

    // A forgotten record is never listed, even if a read of it was written
    // while it was being forgotten.
    apply(
        &store,
        &laptop,
        "forget-elsewhere",
        Change::Forget {
            expected: expected(&saved_elsewhere),
        },
    )
    .await;
    Read::injected(9_000)
        .from("codex-chat")
        .naming(there, &elsewhere)
        .seed(&store, group)
        .await;
    // Forgetting it deleted the read that named it, which also gave the
    // chat another record at its start.
    let mut kept = vec![(asked.clone(), 2, 0), (both.clone(), 1, 0)];
    kept.sort();
    assert_eq!(recalled(&store, &identity, "codex-chat", None).await, kept);
    // A forgotten chat recalled nothing, even with a read written while it
    // was being forgotten.
    store.forget(&identity, "codex-chat").await.unwrap();
    Read::asked("recall_records", 10_000)
        .from("codex-chat")
        .naming(here, &both)
        .seed(&store, group)
        .await;
    assert_eq!(
        recalled(&store, &identity, "codex-chat", None).await,
        Vec::new()
    );
    assert_eq!(
        recalled(&store, &identity, "chat", None).await,
        [(other, 1, 0)]
    );
    store.retire(&laptop).await.unwrap();
    store.retire(&identity).await.unwrap();
}
