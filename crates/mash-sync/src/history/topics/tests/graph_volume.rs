//! The graph explorer's reads at the volume of a real history: about 1,800
//! chats holding over a hundred thousand messages and tens of thousands of
//! references. A node's links, their labels and a find each come back well
//! within a second, because each binds the node's key in the relation it
//! reads; the whole-history views stay usable for agents' own SQL.
use super::*;
use crate::shared::protocol::graph::{NodeKind, NodeRef};
use std::time::{Duration, Instant};

const CHATS: usize = 1800;
const MESSAGES: i64 = 60;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
#[expect(
    clippy::too_many_lines,
    reason = "one realistic history, then every read the explorer makes, timed"
)]
async fn postgres_graph_reads_stay_fast_at_realistic_volume() {
    // Writing the history takes minutes, so this runs when asked for: before
    // changing how the graph or the references it reads are queried.
    if std::env::var_os("MASH_TEST_GRAPH_VOLUME").is_none() {
        eprintln!("set MASH_TEST_GRAPH_VOLUME=1 to time the graph reads at volume");
        return;
    }
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&url, &reader)
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "volume");
    store.admit(&identity).await.unwrap();
    let written = Instant::now();
    let mut transaction = store.write(&identity).await.unwrap();
    for index in 0..CHATS {
        if index % 25 == 24 {
            transaction.commit().await.unwrap();
            transaction = store.write(&identity).await.unwrap();
        }
        let mut record = chat();
        record.id = format!("chat-{index}");
        record.repository = Some(format!("Example/Repo{}", index % 40));
        record.project = Some(format!("/work/repo{}", index % 40));
        let messages: Vec<_> = (0..MESSAGES)
            .map(|ordinal| {
                let role = if ordinal % 2 == 0 {
                    Role::User
                } else {
                    Role::Assistant
                };
                let mut message = message(&format!("m-{index}-{ordinal}"), ordinal, role);
                message.chat_id.clone_from(&record.id);
                // Every other message names a pull request: popular ones
                // are shared by many chats, as a busy repository's are.
                if ordinal % 2 == 1 {
                    message.content = format!(
                        "see https://github.com/example/atlas/pull/{} and commit {:07x}",
                        (index * 7 + usize::try_from(ordinal).unwrap()) % 900,
                        index * 1000 + usize::try_from(ordinal).unwrap()
                    );
                    message.projection.clone_from(&message.content);
                }
                message
            })
            .collect();
        replace_chat(&mut transaction, &identity, &record, &messages)
            .await
            .unwrap();
    }
    transaction.commit().await.unwrap();
    eprintln!("wrote {CHATS} chats in {:?}", written.elapsed());
    // Fresh statistics, as autovacuum would have gathered by now.
    let mut statistics = store.pool.begin().await.unwrap();
    for statement in [
        "SET LOCAL statement_timeout=0",
        "ANALYZE mash.chats, mash.messages, mash.message_analytics, mash.chat_references",
    ] {
        sqlx::query(statement)
            .execute(&mut *statistics)
            .await
            .unwrap();
    }
    statistics.commit().await.unwrap();
    let references: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.chat_references WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert!(references > 50_000, "{references} references");

    let timed = |read: analytics::graph::Read, selection: Option<analytics::QueryScope>| {
        let store = &store;
        let identity = &identity;
        async move {
            let began = Instant::now();
            let rows = store
                .analyze_uncovered(
                    identity,
                    std::slice::from_ref(&identity.node_id),
                    &analytics::Query {
                        sql: read.sql,
                        nodes: None,
                        selection,
                        parameters: read.parameters,
                        limits: analytics::Limits {
                            max_rows: 2000,
                            max_bytes: 4 * 1024 * 1024,
                            timeout_ms: 30_000,
                        },
                    },
                )
                .await
                .unwrap()
                .rows;
            (began.elapsed(), rows)
        }
    };
    let at = |kind: NodeKind, scope: &str, key: &str| NodeRef {
        kind,
        scope: scope.into(),
        key: key.into(),
    };
    // Before reads were bound to their node, a chat's labels and a find
    // each took 15 to 30 seconds here. Each read is timed at its best of
    // three, so a busy machine's pauses do not decide the result.
    let budget = Duration::from_secs(2);
    let best = |read: &analytics::graph::Read, selection: &Option<analytics::QueryScope>| {
        let read = analytics::graph::Read {
            sql: read.sql.clone(),
            parameters: read.parameters.clone(),
        };
        let selection = selection.clone();
        let timed = &timed;
        async move {
            let mut best = Duration::MAX;
            let mut rows = Vec::new();
            for _ in 0..3 {
                let (spent, found) = timed(
                    analytics::graph::Read {
                        sql: read.sql.clone(),
                        parameters: read.parameters.clone(),
                    },
                    selection.clone(),
                )
                .await;
                best = best.min(spent);
                rows = found;
            }
            (best, rows)
        }
    };
    let chat = at(NodeKind::Chat, &identity.node_id, "chat-900");
    let pull = at(NodeKind::PullRequest, "", "github.com/example/atlas#450");
    let mut worst = Duration::ZERO;
    // A period narrows the chats links come from: each reference then
    // checks its own message.
    let period = Some(analytics::QueryScope {
        start: Some(1),
        ..analytics::QueryScope::default()
    });
    for (focus, selection) in [
        (chat.clone(), None),
        (pull.clone(), None),
        (chat.clone(), period.clone()),
        (pull.clone(), period.clone()),
    ] {
        let (spent, rows) = best(&analytics::graph::links(&focus, 12), &selection).await;
        assert!(!rows.is_empty(), "{focus:?}");
        let named: Vec<NodeRef> = rows
            .iter()
            .filter_map(|row| match (&row[3], &row[4], &row[5]) {
                (Scalar::Text(kind), Scalar::Text(scope), Scalar::Text(key)) => Some(NodeRef {
                    kind: NodeKind::parse(kind)?,
                    scope: scope.clone(),
                    key: key.clone(),
                }),
                _ => None,
            })
            .chain([focus.clone()])
            .collect();
        let (labelled, labels) = best(&analytics::graph::labels(&named).unwrap(), &selection).await;
        assert!(labels.len() >= named.len() / 2, "{focus:?}");
        eprintln!(
            "{:?} (period {}): links {spent:?}, labels {labelled:?}",
            focus.kind,
            selection.is_some()
        );
        worst = worst.max(spent).max(labelled);
    }
    for selection in [None, period] {
        let (found, rows) = best(
            &analytics::graph::find("atlas#45", &NodeKind::ALL, 20).unwrap(),
            &selection,
        )
        .await;
        eprintln!("find (period {}) {found:?}", selection.is_some());
        assert_ne!(rows, Vec::<Vec<Scalar>>::new());
        worst = worst.max(found);
    }
    assert!(worst < budget, "the slowest read took {worst:?}");
    // The whole-history view still answers an agent's count.
    let began = Instant::now();
    let (_, _) = timed(
        analytics::graph::Read {
            sql: "SELECT relation,count(*) AS links FROM graph_edges GROUP BY relation".into(),
            parameters: std::collections::BTreeMap::new(),
        },
        None,
    )
    .await;
    eprintln!("whole graph_edges count {:?}", began.elapsed());
    store.retire(&identity).await.unwrap();
}
