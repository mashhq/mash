//! The read signal's views over the usage log: `memory_reads` and
//! `memory_misses`. Events are seeded straight into the log, so a test can
//! place one that names something forgotten, as a racing write would.
use super::Scalar;
use super::memory_tests::{apply, cite, note, read, store, text};
use crate::{
    history::HistoryStore,
    records::{self, Change, EvidenceUse, NoteState, Scope},
    shared::server::Identity,
};
use serde_json::{Value, json};

mod generated;
mod leaned;
mod recalled;
mod scope;
mod served;

/// One usage event as the service would have written it.
#[derive(Debug, Clone)]
pub(super) struct Read {
    node: String,
    at: i64,
    operation: &'static str,
    caller: Option<&'static str>,
    client: Option<&'static str>,
    session: Option<String>,
    query: Option<&'static str>,
    parameters: Value,
    outcome: &'static str,
    results: Vec<Value>,
}

impl Read {
    /// An agent's own read through MCP, from the fixture's machine.
    pub(super) fn asked(operation: &'static str, at: i64) -> Self {
        Self {
            node: "analytics".into(),
            at,
            operation,
            caller: Some("mcp"),
            client: Some("claude-code"),
            session: None,
            query: None,
            parameters: json!({}),
            outcome: "ok",
            results: Vec::new(),
        }
    }

    /// A recall the plugin's hook made for the agent.
    pub(super) fn injected(at: i64) -> Self {
        Self {
            caller: Some("hook"),
            client: Some("mash-recall-hook"),
            ..Self::asked("recall_records", at)
        }
    }

    pub(super) fn by(mut self, caller: Option<&'static str>, client: Option<&'static str>) -> Self {
        (self.caller, self.client) = (caller, client);
        self
    }

    pub(super) fn on(mut self, node: &str) -> Self {
        self.node = node.into();
        self
    }

    pub(super) fn from(mut self, session: &str) -> Self {
        self.session = Some(session.into());
        self
    }

    pub(super) fn with(mut self, parameters: Value) -> Self {
        self.parameters = parameters;
        self
    }

    pub(super) fn naming(mut self, node: &str, record: &str) -> Self {
        let rank = self.results.len();
        self.results
            .push(json!({ "node": node, "record": record, "rank": rank }));
        self
    }

    pub(super) fn showing(mut self, node: &str, chat: &str, message: &str) -> Self {
        let rank = self.results.len();
        self.results
            .push(json!({ "node": node, "chat": chat, "message": message, "rank": rank }));
        self
    }

    pub(super) async fn seed(&self, store: &HistoryStore, group: &str) {
        sqlx::query(
            "INSERT INTO mash.usage_events(group_id,node_id,occurred_at,operation,caller,client,
                 caller_session,query,parameters,outcome,result_count,results,latency_ms)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,1)",
        )
        .bind(group)
        .bind(&self.node)
        .bind(self.at)
        .bind(self.operation)
        .bind(self.caller)
        .bind(self.client)
        .bind(&self.session)
        .bind(self.query)
        .bind(sqlx::types::Json(&self.parameters))
        .bind(self.outcome)
        .bind(i64::try_from(self.results.len()).unwrap())
        .bind(sqlx::types::Json(&self.results))
        .execute(&store.pool)
        .await
        .unwrap();
    }
}

pub(super) async fn save(
    store: &HistoryStore,
    identity: &Identity,
    statement: &str,
    message: &str,
) -> records::Receipt {
    apply(
        store,
        identity,
        statement,
        Change::Create {
            scope: Scope::Personal,
            body: note(statement, NoteState::Active),
            evidence: vec![cite(message, EvidenceUse::Endorsement)],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    )
    .await
}

async fn logged(store: &HistoryStore, group: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM mash.usage_events WHERE group_id=$1")
        .bind(group)
        .fetch_one(&store.pool)
        .await
        .unwrap()
}

const fn flag(value: bool) -> Scalar {
    Scalar::Boolean(value)
}

#[expect(clippy::too_many_lines, reason = "one seeded log read from every side")]
#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_reads_tell_injected_from_asked_and_who_opened_what() {
    let (store, identity) = store().await;
    let group = identity.group_id.as_str();
    let nodes = [identity.node_id.clone()];
    let shown = save(&store, &identity, "Shown", "message-0")
        .await
        .record_id;
    let quiet = save(&store, &identity, "Quiet", "message-1")
        .await
        .record_id;
    save(&store, &identity, "Unread", "message-2").await;
    let here = "analytics";
    for event in [
        // The hook shows the record at session start and beside a file, in
        // the Codex chat; the agent then looks it up.
        Read::injected(1_000)
            .from("codex-chat")
            .naming(here, &shown)
            .naming(here, &quiet),
        Read::injected(2_000)
            .from("codex-chat")
            .with(json!({ "file": "src/lib.rs" }))
            .naming(here, &shown),
        Read::asked("get_record", 3_000)
            .from("codex-chat")
            .naming(here, &shown),
        // An agent whose chat is not indexed recalls it, then views the
        // message it cites.
        Read::asked("recall_records", 4_000)
            .from("unindexed")
            .naming(here, &shown),
        Read::asked("view", 5_000)
            .from("unindexed")
            .showing(here, "chat", "message-0"),
        // The dashboard lists it; a failed read and one without a caller.
        Read::asked("list_records", 6_000)
            .by(Some("dashboard"), None)
            .naming(here, &shown),
        Read {
            outcome: "error",
            ..Read::asked("get_record", 7_000).naming(here, &shown)
        },
        Read::asked("list_records", 8_000)
            .by(None, None)
            .naming(here, &quiet),
        // A hook named only by its client, as an older Mash sends it.
        Read::asked("recall_records", 9_000)
            .by(Some("mcp"), Some("mash-recall-hook"))
            .naming(here, &quiet),
    ] {
        event.seed(&store, group).await;
    }
    let rows = read(
        &store,
        &identity,
        &nodes,
        &format!(
            "SELECT tool,asked,opened,agent,chat_id,node,machine FROM memory_reads
             WHERE record_id='{shown}' ORDER BY read_at"
        ),
    )
    .await;
    let (analytics, codex) = (text("analytics"), text("codex"));
    let chat = text("codex-chat");
    let row = |tool: &str, asked: bool, opened: bool, agent: Scalar, chat: Scalar| {
        vec![
            text(tool),
            flag(asked),
            flag(opened),
            agent,
            chat,
            analytics.clone(),
            analytics.clone(),
        ]
    };
    assert_eq!(
        rows,
        [
            row("session_start", false, true, codex.clone(), chat.clone()),
            row("file_hint", false, true, codex.clone(), chat.clone()),
            row("get_record", true, false, codex.clone(), chat.clone()),
            row("recall", true, true, text("claude-code"), Scalar::Null),
            row("dashboard", true, false, Scalar::Null, Scalar::Null),
        ]
    );
    let quiet_rows = read(
        &store,
        &identity,
        &nodes,
        &format!(
            "SELECT tool,asked,opened,agent FROM memory_reads WHERE record_id='{quiet}' ORDER BY read_at"
        ),
    )
    .await;
    assert_eq!(
        quiet_rows,
        [
            vec![text("session_start"), flag(false), flag(false), codex],
            vec![text("list_records"), flag(true), flag(false), Scalar::Null],
            vec![
                text("session_start"),
                flag(false),
                flag(false),
                Scalar::Null
            ],
        ]
    );
    // Each record's signal, with the one nobody read: the guide's query.
    let signal = read(
        &store,
        &identity,
        &nodes,
        "SELECT m.body,
                count(r.record_id) FILTER (WHERE r.asked AND r.tool <> 'dashboard') AS asked,
                count(r.record_id) FILTER (WHERE NOT r.asked) AS shown,
                max(r.read_at) IS NOT NULL AS read
         FROM memory_records m
         LEFT JOIN memory_reads r ON (r.source_id,r.record_id)=(m.source_id,m.id)
         GROUP BY m.body ORDER BY m.body",
    )
    .await;
    assert_eq!(
        signal,
        [
            vec![
                text("Quiet"),
                Scalar::Integer(1),
                Scalar::Integer(2),
                flag(true)
            ],
            vec![
                text("Shown"),
                Scalar::Integer(2),
                Scalar::Integer(2),
                flag(true)
            ],
            vec![
                text("Unread"),
                Scalar::Integer(0),
                Scalar::Integer(0),
                flag(false)
            ],
        ]
    );
    // A read joins back to its usage event.
    let joined = read(
        &store,
        &identity,
        &nodes,
        "SELECT count(*) FROM memory_reads r
         JOIN usage u ON (u.source_id,u.id)=(r.usage_source_id,r.usage_id)
         WHERE u.operation='get_record'",
    )
    .await;
    assert_eq!(joined, [[Scalar::Integer(1)]]);
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_misses_count_empty_recalls_without_their_words() {
    let (store, identity) = store().await;
    let group = identity.group_id.as_str();
    let nodes = [identity.node_id.clone()];
    let found = save(&store, &identity, "Found", "message-0")
        .await
        .record_id;
    let repository =
        json!({ "scope": { "kind": "repository", "identity": "github.com/acme/widgets" } });
    let project =
        json!({ "scope": { "kind": "local_project", "path": "/work/widgets" }, "file": "a.rs" });
    for event in [
        Read {
            query: Some("the secret words"),
            ..Read::asked("recall_records", 1_000)
                .from("codex-chat")
                .with(repository.clone())
        },
        Read::injected(2_000).with(project),
        Read::injected(3_000).with(json!({ "scope": { "kind": "personal" } })),
        // Not misses: a recall that found something, one that failed, and
        // an empty list.
        Read::asked("recall_records", 4_000)
            .with(repository.clone())
            .naming("analytics", &found),
        Read {
            outcome: "error",
            ..Read::asked("recall_records", 5_000).with(repository)
        },
        Read::asked("list_records", 6_000),
    ] {
        event.seed(&store, group).await;
    }
    let rows = read(
        &store,
        &identity,
        &nodes,
        "SELECT tool,asked,queried,scope_kind,project,agent,chat_id,node FROM memory_misses ORDER BY read_at",
    )
    .await;
    let analytics = text("analytics");
    assert_eq!(
        rows,
        [
            vec![
                text("recall"),
                flag(true),
                flag(true),
                text("repository"),
                text("github.com/acme/widgets"),
                text("codex"),
                text("codex-chat"),
                analytics.clone()
            ],
            vec![
                text("file_hint"),
                flag(false),
                flag(false),
                text("local_project"),
                text("/work/widgets"),
                Scalar::Null,
                Scalar::Null,
                analytics.clone()
            ],
            vec![
                text("session_start"),
                flag(false),
                flag(false),
                text("personal"),
                Scalar::Null,
                Scalar::Null,
                Scalar::Null,
                analytics
            ],
        ]
    );
    // Neither view has a column that could hold the words asked with.
    for view in ["memory_reads", "memory_misses"] {
        let columns: Vec<String> = sqlx::query_scalar(
            "SELECT attname::text FROM pg_attribute WHERE attrelid=$1::regclass AND attnum>0",
        )
        .bind(format!("mash_analytics_v1.{view}"))
        .fetch_all(&store.pool)
        .await
        .unwrap();
        assert!(
            !columns
                .iter()
                .any(|column| column == "query" || column == "parameters"),
            "{columns:?}"
        );
        let everything = read(&store, &identity, &nodes, &format!("SELECT * FROM {view}")).await;
        assert!(!format!("{everything:?}").contains("secret words"));
    }
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_reads_hide_forgotten_records_and_forgotten_chats() {
    let (store, identity) = store().await;
    let group = identity.group_id.as_str();
    let nodes = [identity.node_id.clone()];
    let kept = save(&store, &identity, "Kept", "message-0").await;
    let removed = save(&store, &identity, "Removed", "message-1").await;
    let here = "analytics";
    let from_chat = Read::injected(1_000)
        .from("codex-chat")
        .naming(here, &kept.record_id);
    let of_removed = Read::asked("get_record", 2_000).naming(here, &removed.record_id);
    let miss = Read::asked("recall_records", 3_000).from("codex-chat");
    let stays = Read::asked("recall_records", 4_000).naming(here, &kept.record_id);
    for event in [&from_chat, &of_removed, &miss, &stays] {
        event.seed(&store, group).await;
    }
    let counts = "SELECT (SELECT count(*) FROM memory_reads) AS reads,(SELECT count(*) FROM memory_misses) AS misses";
    assert_eq!(
        read(&store, &identity, &nodes, counts).await,
        [[Scalar::Integer(3), Scalar::Integer(1)]]
    );
    // Forgetting deletes the events that named the record or came from the
    // chat; the log keeps the one unrelated read.
    apply(
        &store,
        &identity,
        "forget",
        Change::Forget {
            expected: super::memory_tests::expected(&removed),
        },
    )
    .await;
    store.forget(&identity, "codex-chat").await.unwrap();
    assert_eq!(logged(&store, group).await, 1);
    // Events written while the forget ran are in the log until it is next
    // pruned, and the views already leave them out.
    for event in [&from_chat, &of_removed, &miss] {
        event.seed(&store, group).await;
    }
    assert_eq!(logged(&store, group).await, 4);
    assert_eq!(
        read(&store, &identity, &nodes, counts).await,
        [[Scalar::Integer(1), Scalar::Integer(0)]]
    );
    let left = read(
        &store,
        &identity,
        &nodes,
        "SELECT record_id,tool FROM memory_reads",
    )
    .await;
    assert_eq!(left, [[text(&kept.record_id), text("recall")]]);
    store.retire(&identity).await.unwrap();
}
