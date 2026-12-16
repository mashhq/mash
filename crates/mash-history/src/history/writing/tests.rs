//! Writing a chat by difference leaves exactly the rows writing it whole
//! leaves: the old writer deleted the chat, cascading through everything
//! derived from it, and wrote it again.
use crate::history::{HistoryStore, replace_chat, token};
use crate::shared::protocol::{ChatRecord, MessageRecord};
use crate::{
    message_context::MessageContext, role::Role, shared::server::Identity, tools::Activity,
};
use proptest::prelude::*;

/// Every canonical and derived row of a machine, without the machine's name,
/// in a stable order.
pub(in crate::history) async fn snapshot(
    store: &HistoryStore,
    identity: &Identity,
) -> serde_json::Value {
    let mut tables = serde_json::Map::new();
    for table in [
        "chats",
        "messages",
        "message_payloads",
        "message_analytics",
        "turns",
        "tool_activity",
        "chat_references",
        "chat_sessions",
        "chat_activity_spans",
        "project_lookup",
        "source_contributions",
        "source_messages",
        "source_lineage",
        "tombstones",
    ] {
        let rows: serde_json::Value = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT coalesce(jsonb_agg(r ORDER BY r::text),'[]') FROM (SELECT to_jsonb(t)-'node_id'-'forgotten_at' AS r FROM mash.{table} t WHERE group_id=$1 AND node_id=$2) rows"
        )))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_one(&store.pool)
        .await
        .unwrap();
        tables.insert(table.into(), rows);
    }
    serde_json::Value::Object(tables)
}

/// What a write derived from the messages it carried equals deriving the
/// stored chat again: doing so changes no row.
pub(in crate::history) async fn assert_derived(store: &HistoryStore, identity: &Identity) {
    let chats: Vec<(String, String)> =
        sqlx::query_as("SELECT id,provider FROM mash.chats WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_all(&store.pool)
            .await
            .unwrap();
    let before = snapshot(store, identity).await;
    for (chat, provider) in chats {
        let mut transaction = store.write(identity).await.unwrap();
        crate::history::writing::derive_stored(
            &mut transaction,
            identity,
            &chat,
            provider.parse().unwrap(),
        )
        .await
        .unwrap();
        transaction.commit().await.unwrap();
    }
    assert_eq!(before, snapshot(store, identity).await);
}

/// One message of a generated chat.
#[derive(Clone, Debug)]
struct Spec {
    id: u16,
    role: u8,
    text: u8,
    /// An earlier message this one answers, when it branches.
    parent: Option<u16>,
    tool: u8,
    time: Option<u8>,
}

#[derive(Clone, Debug)]
enum Step {
    Append(Vec<(u8, u8, u8, Option<u8>)>),
    Edit(usize, u8),
    Swap(usize, usize),
    Branch(usize, usize),
    Remove(usize),
    /// Every message read again under other rules.
    Reinterpret(u8),
    Title(u8),
    Forget,
}

fn step() -> impl Strategy<Value = Step> {
    let spec = (
        any::<u8>(),
        any::<u8>(),
        any::<u8>(),
        proptest::option::of(any::<u8>()),
    );
    prop_oneof![
        5 => proptest::collection::vec(spec, 1..6).prop_map(Step::Append),
        2 => (0usize..32, any::<u8>()).prop_map(|(at, text)| Step::Edit(at, text)),
        1 => (0usize..32, 0usize..32).prop_map(|(a, b)| Step::Swap(a, b)),
        1 => (0usize..32, 0usize..32).prop_map(|(a, b)| Step::Branch(a, b)),
        1 => (0usize..32).prop_map(Step::Remove),
        1 => any::<u8>().prop_map(Step::Reinterpret),
        1 => any::<u8>().prop_map(Step::Title),
        1 => Just(Step::Forget),
    ]
}

#[derive(Clone, Debug, Default)]
struct State {
    messages: Vec<Spec>,
    title: u8,
    next: u16,
}

impl State {
    fn apply(&mut self, step: &Step) {
        let len = self.messages.len();
        match step {
            Step::Append(specs) => {
                for (role, text, tool, time) in specs {
                    self.messages.push(Spec {
                        id: self.next,
                        role: *role,
                        text: *text,
                        parent: None,
                        tool: *tool,
                        time: *time,
                    });
                    self.next += 1;
                }
            }
            Step::Edit(at, text) if len > 0 => self.messages[at % len].text = *text,
            Step::Swap(a, b) if len > 0 => self.messages.swap(a % len, b % len),
            Step::Branch(at, parent) if len > 1 => {
                let at = at % len;
                let parent = self.messages[parent % len].id;
                self.messages[at].parent = Some(parent);
            }
            Step::Remove(at) if len > 0 => {
                self.messages.remove(at % len);
            }
            Step::Reinterpret(shift) => {
                for message in &mut self.messages {
                    message.text = message.text.wrapping_add(*shift);
                }
            }
            Step::Title(title) => self.title = *title,
            _ => {}
        }
    }

    fn chat(&self) -> ChatRecord {
        let mut chat = crate::history::tests::chat();
        chat.title = Some(format!("Chat {}", self.title % 3));
        chat
    }

    /// The chat's canonical messages: parents that no longer precede their
    /// child fall back to the linear context, as an adapter would read them.
    fn records(&self) -> Vec<MessageRecord> {
        let mut seen = std::collections::HashSet::new();
        self.messages
            .iter()
            .enumerate()
            .map(|(ordinal, spec)| {
                let id = format!("m{}", spec.id);
                let mut message = crate::history::tests::message(
                    &id,
                    i64::try_from(ordinal).unwrap(),
                    match spec.role % 3 {
                        0 => Role::User,
                        1 => Role::Assistant,
                        _ => Role::Tool,
                    },
                );
                message.content = match spec.text % 5 {
                    0 => format!("plain words {}", spec.text),
                    1 => format!("edited crates/app/src/file{}.rs today", spec.text % 4),
                    2 => format!("see https://github.com/acme/app/pull/{}", spec.text % 4),
                    3 => format!("a nul \0 in {}", spec.text),
                    _ => String::new(),
                };
                message.projection = if message.role == Role::Tool {
                    String::new()
                } else {
                    message.content.clone()
                };
                // Seconds apart, and now and then past the idle time that
                // ends a working session.
                message.created_at = spec.time.map(|time| {
                    1000 + i64::from(time % 8) * 1000 + i64::from(time / 64) * 2_000_000
                });
                message.tools = match spec.tool % 4 {
                    1 if spec.tool % 8 == 5 => Activity::call(
                        Some("Bash"),
                        Some(&format!("call{}", spec.tool % 3)),
                        Some(&serde_json::json!({
                            "command": format!("cd /w && cargo test {}", spec.text % 3)
                        })),
                    ),
                    1 => {
                        Activity::call(Some(&format!("call{}", spec.tool % 3)), Some("shell"), None)
                    }
                    2 => {
                        if spec.text % 2 == 0 {
                            message.content = format!(
                                "{{\"output\":\"done\",\"metadata\":{{\"exit_code\":{}}}}}",
                                spec.text % 3
                            );
                        }
                        Activity::result(Some(&format!("call{}", spec.tool % 3)), None)
                    }
                    _ => Activity::default(),
                };
                message.context = match spec.parent.map(|parent| format!("m{parent}")) {
                    Some(parent) if seen.contains(&parent) => MessageContext::Parent { id: parent },
                    _ => MessageContext::Linear,
                };
                seen.insert(id);
                message
            })
            .collect()
    }
}

async fn write(
    store: &HistoryStore,
    identity: &Identity,
    state: &State,
    whole: bool,
) -> Option<crate::history::Written> {
    let mut transaction = store.write(identity).await.unwrap();
    if whole {
        sqlx::query("DELETE FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id='chat'")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .execute(&mut *transaction)
            .await
            .unwrap();
    }
    let written = replace_chat(&mut transaction, identity, &state.chat(), &state.records()).await;
    if let Ok(written) = written {
        transaction.commit().await.unwrap();
        Some(written)
    } else {
        transaction.rollback().await.unwrap();
        None
    }
}

/// What the model says the stored messages are, read independently of
/// either writer.
async fn expected(store: &HistoryStore, identity: &Identity, state: &State, forgotten: bool) {
    let stored: Vec<(String, i64, Vec<u8>, Option<String>)> = sqlx::query_as(
        "SELECT m.id,m.ordinal,p.content,m.context_parent FROM mash.messages m JOIN mash.message_payloads p USING(group_id,node_id,id) WHERE m.group_id=$1 AND m.node_id=$2 ORDER BY m.ordinal",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_all(&store.pool)
    .await
    .unwrap();
    let wanted: Vec<_> = if forgotten {
        Vec::new()
    } else {
        state
            .records()
            .into_iter()
            .map(|message| {
                (
                    message.id,
                    message.ordinal,
                    message.content.into_bytes(),
                    message.context.parent().map(str::to_owned),
                )
            })
            .collect()
    };
    assert_eq!(stored, wanted);
}

/// Writes that succeeded, and message rows they left untouched, over all cases.
#[derive(Default)]
struct Seen {
    written: u64,
    kept: u64,
}

async fn case(store: &HistoryStore, steps: &[Step], seen: &mut Seen) {
    let group = token().unwrap();
    let machine = |node: &str| Identity {
        group_id: group.clone(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    };
    let (difference, whole) = (machine("difference"), machine("whole"));
    store.admit(&difference).await.unwrap();
    store.admit(&whole).await.unwrap();
    let mut state = State::default();
    let mut forgotten = false;
    for step in steps {
        if matches!(step, Step::Forget) {
            // Forgetting a chat that was never stored leaves no tombstone.
            let outcomes = [
                store.forget(&difference, "chat").await.unwrap().forgotten,
                store.forget(&whole, "chat").await.unwrap().forgotten,
            ];
            assert_eq!(outcomes[0], outcomes[1]);
            forgotten |= outcomes[0];
        }
        state.apply(step);
        let written = write(store, &difference, &state, false).await;
        let rewritten = write(store, &whole, &state, true).await;
        assert_eq!(written.is_some(), rewritten.is_some(), "{step:?}");
        assert_eq!(
            snapshot(store, &difference).await,
            snapshot(store, &whole).await,
            "{step:?}"
        );
        for identity in [&difference, &whole] {
            crate::history::tests::message_analytics::assert_projection(store, identity).await;
            assert_derived(store, identity).await;
        }
        if let Some(written) = written {
            expected(store, &difference, &state, forgotten).await;
            seen.written += 1;
            seen.kept += written.kept;
        }
    }
    store.retire(&difference).await.unwrap();
    store.retire(&whole).await.unwrap();
}

#[test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
fn postgres_writing_by_difference_equals_writing_whole() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let store = runtime
        .block_on(HistoryStore::open(
            &std::env::var("MASH_TEST_POSTGRES_URL").unwrap(),
        ))
        .unwrap();
    let seen = std::cell::RefCell::new(Seen::default());
    // One known history first: a chat that grows keeps what it had.
    let known = [
        Step::Append(vec![(0, 1, 0, Some(1)), (1, 2, 1, Some(2))]),
        Step::Append(vec![(2, 3, 2, None)]),
    ];
    runtime.block_on(case(&store, &known, &mut seen.borrow_mut()));
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 32,
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    runner
        .run(&proptest::collection::vec(step(), 1..10), |steps| {
            runtime.block_on(case(&store, &steps, &mut seen.borrow_mut()));
            Ok(())
        })
        .unwrap();
    // The cases exercised the writer rather than only its refusals.
    let seen = seen.into_inner();
    assert!(
        seen.written > 2 && seen.kept > 1,
        "{} {}",
        seen.written,
        seen.kept
    );
}
