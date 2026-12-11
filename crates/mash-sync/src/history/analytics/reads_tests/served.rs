//! A record's `reads`, as `get_record` and `list_records` answer it.
use super::{Read, save};
use crate::{
    history::analytics::memory_tests::{codex_chat, store},
    records::{self, Reads},
    shared::server::Identity,
};

#[expect(clippy::too_many_lines, reason = "one seeded log read from every side")]
#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_records_answer_their_reads_across_the_group_only_when_asked() {
    let (store, identity) = store().await;
    let group = identity.group_id.as_str();
    let laptop = Identity {
        node_id: "laptop".into(),
        ..identity.clone()
    };
    store.admit(&laptop).await.unwrap();
    codex_chat(&store, &laptop).await;
    let read = save(&store, &identity, "Read", "message-0").await.record_id;
    let unread = save(&store, &identity, "Unread", "message-1")
        .await
        .record_id;
    let here = "analytics";
    for event in [
        Read::injected(1_000).from("codex-chat").naming(here, &read),
        Read::injected(2_000).on("laptop").naming(here, &read),
        // Asked from this machine's Codex chat, by Claude Code on the other
        // machine, and by a command that named no agent.
        Read::asked("recall_records", 3_000)
            .by(Some("mcp"), Some("codex-mcp-client"))
            .from("codex-chat")
            .naming(here, &read),
        Read::asked("get_record", 4_000)
            .on("laptop")
            .naming(here, &read),
        Read::asked("list_records", 5_000)
            .by(Some("cli"), None)
            .naming(here, &read),
        // Not counted: the dashboard's list, a failed read, a read of the
        // same ID on another machine, and a view of its source message.
        Read::asked("list_records", 6_000)
            .by(Some("dashboard"), None)
            .naming(here, &read),
        Read {
            outcome: "error",
            ..Read::asked("get_record", 7_000).naming(here, &read)
        },
        Read::asked("get_record", 8_000).naming("laptop", &read),
        Read::asked("view", 9_000).showing(here, "chat", "message-0"),
    ] {
        event.seed(&store, group).await;
    }
    let get = |id: &str, reads: bool| records::Get {
        id: id.to_owned(),
        reads,
        ..Default::default()
    };
    let plain = store
        .get_record(&identity, &get(&read, false))
        .await
        .unwrap();
    assert_eq!(plain.reads, None);
    assert!(!serde_json::to_string(&plain).unwrap().contains("reads"));
    let counted = store
        .get_record(&identity, &get(&read, true))
        .await
        .unwrap();
    assert_eq!(
        counted.reads,
        Some(Reads {
            asked: 3,
            injected: 2,
            last_asked_at: Some(5_000),
            last_injected_at: Some(2_000),
            agents: vec!["claude-code".into(), "codex".into()],
            // The store does not know the service's setting; the counts are
            // of reads since the log's oldest event.
            recording: None,
            since: Some(1_000),
        })
    );
    let never = store
        .get_record(&identity, &get(&unread, true))
        .await
        .unwrap();
    assert_eq!(
        never.reads,
        Some(Reads {
            since: Some(1_000),
            ..Reads::default()
        })
    );
    // A list answers each record's own count, and only when asked.
    let list = |reads: bool| records::List {
        reads,
        ..Default::default()
    };
    let page = store.list_records(&identity, &list(true)).await.unwrap();
    let asked: Vec<(String, u64)> = page
        .records
        .iter()
        .map(|record| (record.id.clone(), record.reads.as_ref().unwrap().asked))
        .collect();
    assert_eq!(asked.len(), 2);
    assert!(asked.contains(&(read.clone(), 3)) && asked.contains(&(unread, 0)));
    let page = store.list_records(&identity, &list(false)).await.unwrap();
    assert!(page.records.iter().all(|record| record.reads.is_none()));
    // A request that does not ask is the request older services accept.
    assert_eq!(
        serde_json::to_value(get(&read, false))
            .unwrap()
            .get("reads"),
        None
    );
    assert_eq!(
        serde_json::to_value(list(false)).unwrap().get("reads"),
        None
    );

    // Reads made from a forgotten chat stop counting, even one written
    // while the chat was being forgotten.
    store.forget(&identity, "codex-chat").await.unwrap();
    Read::asked("recall_records", 10_000)
        .from("codex-chat")
        .naming(here, &read)
        .seed(&store, group)
        .await;
    let after = store
        .get_record(&identity, &get(&read, true))
        .await
        .unwrap();
    assert_eq!(
        after.reads,
        Some(Reads {
            asked: 2,
            injected: 1,
            last_asked_at: Some(5_000),
            last_injected_at: Some(2_000),
            agents: vec!["claude-code".into()],
            recording: None,
            since: after.reads.as_ref().and_then(|reads| reads.since),
        })
    );
    assert!(after.reads.is_some_and(|reads| reads.since.is_some()));
    store.retire(&laptop).await.unwrap();
    store.retire(&identity).await.unwrap();
}
