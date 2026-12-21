//! The session and tool queries against the formulations they replaced, kept
//! here as the definition of their answers: every dated message sorted by
//! source, chat and event order for sessions, and every tool row joined to the
//! selected messages for its endpoints.
use super::super::{
    ChatRef, Column, Query, QueryScope, SCOPE, Scalar, TurnRef, output, parameters,
    tests::{fixture, query},
};
use super::{Evidence, Request, Session, compile};
use crate::{
    history::{HistoryStore, tests::message},
    message_context::MessageContext,
    provider::Provider,
    role::Role,
    shared::{protocol::MessageRecord, server::Identity},
    tools::{Activity, Execution},
};
use sqlx::{AssertSqlSafe, Executor, SqlSafeStr, Statement};
use std::collections::BTreeMap;

const TOOLS_BEFORE: &str = include_str!("reshape_tests/tools_before.sql");
const IDLE_30: i64 = 1_800_000;
/// An idle time just past the default, computed at query time like any
/// other idle time; the fixture's gaps fall on the same side of it as of 30.
const QUERY_TIME_30: f64 = 30.000_000_1;

fn recipes() -> BTreeMap<String, Request> {
    serde_json::from_str(include_str!(
        "../../../../../mash-protocol/src/analytics/builder/recipes.json"
    ))
    .unwrap()
}

/// The session relations as they were built, with the request's own values in
/// place of its numbered parameters.
fn sessions_before() -> &'static str {
    r#"WITH "session_ordered" AS (SELECT "source_id", "chat_id", "id", "ordinal", "created_at", lag("created_at") OVER (PARTITION BY "source_id", "chat_id" ORDER BY "created_at" ASC, "ordinal" ASC, "id" ASC) AS "previous_at" FROM "messages" WHERE "created_at" IS NOT NULL), "session_boundaries" AS (SELECT *, CAST((CASE WHEN ("previous_at" IS NULL OR (EXTRACT(EPOCH FROM "created_at" - "previous_at")) / $sixty > $idle) THEN $one ELSE $zero END) AS INTEGER) AS "starts_session" FROM "session_ordered"), "session_numbered" AS (SELECT *, SUM("starts_session") OVER (PARTITION BY "source_id", "chat_id" ORDER BY "created_at" ASC, "ordinal" ASC, "id" ASC ROWS UNBOUNDED PRECEDING) AS "session_number" FROM "session_boundaries"), "activity_sessions" AS (SELECT "source_id", "chat_id", "session_number", MIN("created_at") AS "started_at", MAX("created_at") AS "ended_at", (EXTRACT(EPOCH FROM MAX("created_at") - MIN("created_at"))) / $sixty AS "elapsed_minutes", COUNT(*) AS "message_count" FROM "session_numbered" GROUP BY "source_id", "chat_id", "session_number") "#
}

/// The compiled request with its session relations replaced by the earlier
/// ones. What follows them is the request's own statement, unchanged.
fn before(compiled: &Query, idle_minutes: f64) -> Query {
    let end = "ON \"k\".\"chat_key\" = \"p\".\"chat_key\") ";
    let tail = &compiled.sql[compiled.sql.find(end).unwrap() + end.len()..];
    let mut parameters: BTreeMap<String, Scalar> = compiled
        .parameters
        .iter()
        .filter(|(name, _)| {
            tail.match_indices(&format!("${name}")).any(|(at, found)| {
                !tail[at + found.len()..].starts_with(|next: char| next.is_ascii_digit())
            })
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    parameters.insert("sixty".into(), Scalar::Integer(60));
    parameters.insert("one".into(), Scalar::Integer(1));
    parameters.insert("zero".into(), Scalar::Integer(0));
    parameters.insert("idle".into(), Scalar::Number(idle_minutes));
    Query {
        sql: format!("{}{tail}", sessions_before()),
        parameters,
        ..compiled.clone()
    }
}

/// Run a request over the tool relation as it was read before: its endpoints
/// found by joining the selected messages.
async fn joined(
    store: &HistoryStore,
    identity: &Identity,
    nodes: &[String],
    request: &Query,
) -> (Vec<Column>, Vec<Vec<Scalar>>) {
    let nodes = request.nodes.as_deref().unwrap_or(nodes);
    let checked = parameters::check(request).unwrap();
    let context = serde_json::json!({"nodes": nodes, "selection": request.selection});
    let mut session = store
        .analytics_session(&identity.group_id, nodes, 10_000)
        .await
        .unwrap();
    let (arguments, types) =
        parameters::arguments(&identity.group_id, &context, &checked, request).unwrap();
    let sql = format!(
        "{SCOPE}{TOOLS_BEFORE} SELECT * FROM ({}) mash_query_answer",
        checked.sql
    );
    let statement = session
        .connection()
        .prepare_with(AssertSqlSafe(sql.clone()).into_sql_str(), &types)
        .await
        .unwrap();
    let columns = output::columns(statement.columns()).unwrap();
    let wrapped = format!("SELECT row_to_json(result)::text FROM ({sql}) result");
    let rows: Vec<String> = sqlx::query_scalar_with(AssertSqlSafe(wrapped), arguments)
        .fetch_all(session.connection())
        .await
        .unwrap();
    session.finish().await.unwrap();
    let rows = rows
        .iter()
        .map(|row| output::row(row, &columns).unwrap())
        .collect();
    (columns, rows)
}

fn call(id: &str, ordinal: i64, at: Option<i64>, call_id: &str) -> MessageRecord {
    let mut record = message(id, ordinal, Role::Assistant);
    record.created_at = at;
    record.projection = String::new();
    record.tools = Activity::call(Some("Bash"), Some(call_id), None);
    record
}

fn returned(id: &str, ordinal: i64, at: Option<i64>, call_id: &str) -> MessageRecord {
    let mut record = message(id, ordinal, Role::Tool);
    record.created_at = at;
    record.projection = String::new();
    record.tools = Activity::result(Some(call_id), Some(false));
    record
}

fn said(id: &str, ordinal: i64, role: Role, at: Option<i64>) -> MessageRecord {
    let mut record = message(id, ordinal, role);
    record.created_at = at;
    record
}

/// One chat holding each kind of tool row and session boundary. `base` moves
/// it in time, so the same ids on another machine fall elsewhere.
fn work(base: i64) -> Vec<MessageRecord> {
    let at = |offset: i64| Some(base + offset);
    let mut measured = returned("measured-result", 4, at(9_000), "measured");
    measured.tools.tool_results[0].execution = Execution::provider(None, Some(40)).present();
    let mut bounded = returned("bounded-result", 18, at(4 * IDLE_30 + 30_000), "bounded");
    bounded.tools.tool_results[0].execution = Execution::boundaries(
        Some("completed".into()),
        Some(base + 4 * IDLE_30 + 21_000),
        Some(base + 4 * IDLE_30 + 26_500),
    )
    .present();
    let mut timed_call = call("timed-call", 19, at(4 * IDLE_30 + 31_000), "timed");
    timed_call.tools.tool_calls[0].execution = Execution::provider(None, Some(7)).present();
    vec![
        said("prompt", 0, Role::User, at(0)),
        call("derived-call", 1, at(1_000), "derived"),
        returned("derived-result", 2, at(4_000), "derived"),
        call("measured-call", 3, at(6_000), "measured"),
        measured,
        // A call with no timestamp has no start and nothing to measure from.
        call("undated-call", 5, None, "undated"),
        returned("undated-result", 6, at(9_500), "undated"),
        // A result stamped with its call's time leaves the duration unknown.
        call("instant-call", 7, at(10_000), "instant"),
        returned("instant-result", 8, at(10_000), "instant"),
        call("open-call", 9, at(11_000), "open"),
        said("reply", 10, Role::Assistant, at(12_000)),
        // Exactly the idle time after the reply: the same session.
        said("second", 11, Role::User, at(12_000 + IDLE_30)),
        call("slow-call", 12, at(13_000 + IDLE_30), "slow"),
        // One millisecond past the idle time: a new session, and a result a
        // time window can leave out.
        returned("slow-result", 13, at(13_001 + 2 * IDLE_30), "slow"),
        returned(
            "orphan-result",
            14,
            at(14_000 + 2 * IDLE_30),
            "never-called",
        ),
        said("undated", 15, Role::Assistant, None),
        said("third", 16, Role::User, at(4 * IDLE_30)),
        call("bounded-call", 17, at(4 * IDLE_30 + 20_000), "bounded"),
        bounded,
        timed_call,
        returned("timed-result", 20, None, "timed"),
    ]
}

async fn write(
    store: &HistoryStore,
    identity: &Identity,
    id: &str,
    provider: Provider,
    subagent: bool,
    mut messages: Vec<MessageRecord>,
) {
    let mut chat = crate::history::tests::chat();
    chat.id = id.into();
    chat.provider = provider;
    chat.project = Some(format!("project-{id}"));
    chat.created_at = messages
        .iter()
        .filter_map(|message| message.created_at)
        .min();
    chat.updated_at = messages
        .iter()
        .filter_map(|message| message.created_at)
        .max();
    if subagent {
        chat.subagent = Some(mash_ingest::subagent::Subagent {
            parent_chat_id: Some("work".into()),
            label: None,
            role: None,
            depth: Some(1),
            finished: None,
            spawn_call_id: None,
        });
    }
    let mut previous: Option<String> = None;
    for message in &mut messages {
        message.chat_id = id.into();
        message.context = previous
            .take()
            .map_or(MessageContext::Root, |id| MessageContext::Parent { id });
        previous = Some(message.id.clone());
    }
    let mut transaction = store.write(identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

/// Two machines with the same chat and message ids at different times, a chat
/// of one message, one of equal timestamps, a subagent chat, a call answered
/// twice, rows as a build before derived durations stored them, and a
/// forgotten chat whose rows are still stored.
async fn history(store: &HistoryStore, identity: &Identity) -> Identity {
    let peer = Identity {
        node_id: "peer".into(),
        ..identity.clone()
    };
    store.admit(&peer).await.unwrap();
    for (target, base) in [
        (identity, 1_000_000),
        (&peer, 1_000_000 + 3 * IDLE_30 + 7_000),
    ] {
        write(
            store,
            target,
            "work",
            Provider::ClaudeCode,
            false,
            work(base),
        )
        .await;
        write(
            store,
            target,
            "single",
            Provider::Opencode,
            false,
            vec![said("only", 0, Role::User, Some(base + 5_000))],
        )
        .await;
    }
    write(
        store,
        identity,
        "ties",
        Provider::Codex,
        false,
        vec![
            said("tie-0", 0, Role::User, Some(2_000_000)),
            said("tie-1", 1, Role::Assistant, Some(2_000_000)),
            said("tie-2", 2, Role::User, Some(2_000_000)),
            said(
                "tie-3",
                3,
                Role::Assistant,
                Some(2_000_000 + IDLE_30 + 60_000),
            ),
            said("tie-4", 4, Role::User, Some(2_000_000 + IDLE_30 + 60_000)),
        ],
    )
    .await;
    let mut twice = vec![
        said("ask", 0, Role::User, Some(3_000_000)),
        call("twice-call", 1, Some(3_001_000), "twice"),
        returned("twice-a", 2, Some(3_002_000), "twice"),
        returned("twice-b", 3, Some(3_003_000), "twice"),
    ];
    write(
        store,
        &peer,
        "sub",
        Provider::ClaudeCode,
        true,
        twice.clone(),
    )
    .await;
    twice.push(call("later-call", 4, Some(3_004_000), "later"));
    twice.push(returned("later-result", 5, Some(3_009_000), "later"));
    write(
        store,
        identity,
        "forgotten",
        Provider::ClaudeCode,
        false,
        twice,
    )
    .await;
    sqlx::query(
        "INSERT INTO mash.tombstones(group_id,node_id,provider,chat_id,forgotten_at)
         VALUES($1,$2,'claude-code','forgotten',1)",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&store.pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE mash.tool_activity SET duration_ms=NULL,started_at=NULL,completed_at=NULL,
            duration_source=NULL,duration_message_id=NULL,duration_status='missing',turn_id=NULL
         WHERE group_id=$1 AND node_id=$2 AND duration_status<>'measured'",
    )
    .bind(&peer.group_id)
    .bind(&peer.node_id)
    .execute(&store.pool)
    .await
    .unwrap();
    peer
}

const BASE: i64 = 1_000_000;
const PEER_BASE: i64 = BASE + 3 * IDLE_30 + 7_000;

/// Selections that cut the history at and beside the times its tool calls,
/// results and session boundaries fall on, and by chat, turn, machine, agent,
/// project and subagent.
async fn selections(
    store: &HistoryStore,
    identity: &Identity,
    nodes: &[String],
) -> Vec<(Option<Vec<String>>, Option<QueryScope>)> {
    let cuts = [
        BASE + 1_000,
        BASE + 4_000,
        BASE + 9_000,
        BASE + 10_000,
        BASE + 12_000 + IDLE_30,
        BASE + 13_001 + 2 * IDLE_30,
        PEER_BASE + 4_000,
        PEER_BASE + 13_000 + IDLE_30,
        BASE + 4 * IDLE_30 + 30_000,
    ];
    let mut scopes = vec![None, Some(QueryScope::default())];
    let window = |start, end| {
        Some(QueryScope {
            start,
            end,
            ..QueryScope::default()
        })
    };
    for (index, time) in cuts.iter().enumerate() {
        scopes.push(window(Some(*time), None));
        scopes.push(window(None, Some(*time)));
        scopes.push(window(Some(*time + 1), None));
        if let Some(end) = cuts.get(index + 2) {
            scopes.push(window(Some(*time), Some(*end + 1)));
        }
    }
    let turns = store
        .analyze(
            identity,
            nodes,
            &query("SELECT source_id,chat_id,id FROM turns ORDER BY 1,2,3"),
        )
        .await
        .unwrap();
    let text = |value: &Scalar| match value {
        Scalar::Text(value) => value.clone(),
        other => panic!("expected text, got {other:?}"),
    };
    let turns: Vec<TurnRef> = turns
        .rows
        .iter()
        .map(|row| TurnRef {
            source_id: text(&row[0]),
            chat_id: text(&row[1]),
            turn_id: text(&row[2]),
        })
        .collect();
    assert!(turns.len() >= 6, "{turns:?}");
    for (index, turn) in turns.iter().enumerate() {
        scopes.push(Some(QueryScope {
            turns: Some(vec![turn.clone()]),
            ..QueryScope::default()
        }));
        if index > 2 {
            continue;
        }
        scopes.push(Some(QueryScope {
            turns: Some(vec![turn.clone()]),
            start: Some(BASE + 4_000),
            end: Some(PEER_BASE + 13_000 + IDLE_30),
            ..QueryScope::default()
        }));
    }
    scopes.push(Some(QueryScope {
        turns: Some(turns.clone()),
        ..QueryScope::default()
    }));
    scopes.push(Some(QueryScope {
        chats: Some(vec![ChatRef {
            source_id: turns[0].source_id.clone(),
            chat_id: "work".into(),
        }]),
        ..QueryScope::default()
    }));
    scopes.push(Some(QueryScope {
        sources: Some(vec![turns[0].source_id.clone()]),
        ..QueryScope::default()
    }));
    scopes.push(Some(QueryScope {
        agents: Some(vec![Provider::ClaudeCode]),
        exclude_subagents: true,
        ..QueryScope::default()
    }));
    scopes.push(Some(QueryScope {
        projects: Some(vec!["project-single".into(), "project-ties".into()]),
        ..QueryScope::default()
    }));
    let mut selections: Vec<_> = scopes.into_iter().map(|scope| (None, scope)).collect();
    for node in nodes {
        selections.push((Some(vec![node.clone()]), None));
        selections.push((Some(vec![node.clone()]), window(Some(BASE + 9_000), None)));
    }
    selections
}

fn evidence(mut request: Request, measure: &str) -> Request {
    request.evidence = Some(Evidence {
        limit: 100,
        measures: vec![measure.into()],
    });
    request
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_reshaped_tool_queries_return_what_the_message_join_returned() {
    let (store, identity) = fixture().await;
    let peer = history(&store, &identity).await;
    let nodes = [identity.node_id.clone(), peer.node_id.clone()];
    let recipes = recipes();
    let rows = serde_json::from_value::<Request>(serde_json::json!({
        "version":1,"grain":"tool_calls",
        "select":["source_id","tool_id","duration_status","duration_ms","derived_duration_ms",
                  "started_at","completed_at","turn_id","pairing_status","status","tool_name","machine"],
        "order_by":[{"field":"source_id"},{"field":"tool_id"}]
    }))
    .unwrap();
    let by_status = serde_json::from_value::<Request>(serde_json::json!({
        "version":1,"measures":[{"name":"tool_calls"},{"name":"measured_tool_calls"},
            {"name":"tool_duration_mean_ms","alias":"mean_ms"},{"name":"tool_duration_p95_ms","alias":"p95_ms"}],
        "group_by":["duration_status","pairing_status","machine"],
        "order_by":[{"field":"duration_status"},{"field":"pairing_status"},{"field":"machine"}]
    }))
    .unwrap();
    let mut requests = vec![
        (
            "legacy columns",
            query(
                "SELECT source_id,id,chat_id,turn_id,call_id,tool_name,tool_kind,call_message_id,
                        result_message_id,status,duration_ms,started_at,completed_at,duration_source,
                        duration_message_id,pairing_status,duration_status,program,program_status,exit_status
                   FROM tool_calls ORDER BY source_id,id",
            ),
        ),
        (
            "endpoints",
            query(
                "SELECT t.source_id,t.id,c.created_at AS called,r.created_at AS returned,d.id AS measured
                 FROM tool_calls t
                 LEFT JOIN messages c ON c.source_id=t.source_id AND c.id=t.call_message_id
                 LEFT JOIN messages r ON r.source_id=t.source_id AND r.id=t.result_message_id
                 LEFT JOIN messages d ON d.source_id=t.source_id AND d.id=t.duration_message_id
                 ORDER BY 1,2",
            ),
        ),
    ];
    for (name, request) in [
        ("tools chart", recipes["tools"].clone()),
        ("tool evidence", recipes["tool_evidence"].clone()),
        (
            "all-call evidence",
            evidence(recipes["tools"].clone(), "calls"),
        ),
        ("tool rows", rows),
        ("by status", by_status),
    ] {
        requests.push((name, compile(&request).unwrap().query));
    }
    let mut seen = std::collections::BTreeSet::new();
    let scopes = selections(&store, &identity, &nodes).await;
    for (index, (selected, scope)) in scopes.iter().enumerate() {
        // The original columns of every row under each selection; the requests built
        // on them under every fifth.
        let count = if index % 5 == 0 { requests.len() } else { 1 };
        for (name, request) in requests.iter().take(count) {
            let mut request = request.clone();
            request.nodes.clone_from(selected);
            request.selection.clone_from(scope);
            let actual = store.analyze(&identity, &nodes, &request).await.unwrap();
            let (columns, expected) = joined(&store, &identity, &nodes, &request).await;
            assert_eq!(
                serde_json::to_value(&actual.columns).unwrap(),
                serde_json::to_value(&columns).unwrap(),
                "{name} {selected:?} {scope:?}"
            );
            assert_eq!(actual.rows, expected, "{name} {selected:?} {scope:?}");
            assert!(!actual.truncated);
            if *name == "legacy columns" {
                // duration_status and pairing_status of each row read.
                for row in &actual.rows {
                    seen.insert((format!("{:?}", row[16]), format!("{:?}", row[15])));
                }
            }
        }
    }
    // The fixture reaches every duration status, and each pairing a window can leave.
    for status in ["measured", "derived", "missing", "ambiguous"] {
        assert!(
            seen.iter().any(|(found, _)| found.contains(status)),
            "{seen:?}"
        );
    }
    for pairing in ["paired", "call_only", "result_only", "ambiguous"] {
        assert!(
            seen.iter().any(|(_, found)| found.contains(pairing)),
            "{seen:?}"
        );
    }
    let forgotten = store
        .analyze(
            &identity,
            &nodes,
            &query("SELECT count(*) FROM tool_calls WHERE chat_id='forgotten'"),
        )
        .await
        .unwrap();
    assert_eq!(forgotten.rows, vec![vec![Scalar::Integer(0)]]);
    store.retire(&peer).await.unwrap();
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "the stored and query-time sessions are checked against the full sort under every selection"
)]
async fn postgres_analytics_reshaped_sessions_return_what_the_full_sort_returned() {
    let (store, identity) = fixture().await;
    let peer = history(&store, &identity).await;
    let nodes = [identity.node_id.clone(), peer.node_id.clone()];
    let recipes = recipes();
    let spans = serde_json::from_value::<Request>(serde_json::json!({
        "version":1,"measures":[{"name":"sessions"},
            {"name":"session_duration_mean_minutes","alias":"mean"},
            {"name":"session_duration_p95_minutes","alias":"p95"}],
        "aggregates":[{"op":"sum","field":"message_count","alias":"messages"},
            {"op":"count_distinct","field":"session_number","alias":"numbered"}],
        "group_by":["machine","agent"],"order_by":[{"field":"machine"},{"field":"agent"}]
    }))
    .unwrap();
    let scopes = selections(&store, &identity, &nodes).await;
    let mut sessions = 0;
    // The stored sessions answer at the default idle time. Without a time
    // window or a turn selection every message of a selected chat is
    // selected, so they are the sessions the full sort makes of them.
    for (name, request) in [
        ("session rows", recipes["session_rows"].clone()),
        ("sessions chart", recipes["sessions"].clone()),
        ("session spans", spans.clone()),
    ] {
        let mut computed = request.clone();
        computed.session = Some(Session {
            idle_minutes: QUERY_TIME_30,
        });
        let reference = before(&compile(&computed).unwrap().query, 30.0);
        let stored = compile(&request).unwrap().query;
        for (selected, scope) in &scopes {
            if scope.as_ref().is_some_and(|scope| {
                scope.start.is_some() || scope.end.is_some() || scope.turns.is_some()
            }) {
                continue;
            }
            let mut actual = stored.clone();
            let mut expected = reference.clone();
            for query in [&mut actual, &mut expected] {
                query.nodes.clone_from(selected);
                query.selection.clone_from(scope);
            }
            let actual = store.analyze(&identity, &nodes, &actual).await.unwrap();
            let expected = store.analyze(&identity, &nodes, &expected).await.unwrap();
            assert_eq!(
                actual.rows, expected.rows,
                "stored {name} {selected:?} {scope:?}"
            );
        }
    }
    // The query-time sessions themselves: an idle time six microseconds
    // past the default, which every gap in the fixture falls on the same
    // side of, a gap the fixture holds exactly (three seconds), one beside
    // it, and one no gap reaches.
    for idle_minutes in [QUERY_TIME_30, 0.05, 0.049_999, 0.5, 100_000.0] {
        for (name, mut request) in [
            ("session rows", recipes["session_rows"].clone()),
            ("sessions chart", recipes["sessions"].clone()),
            (
                "session evidence",
                evidence(recipes["sessions"].clone(), "sessions"),
            ),
            ("session spans", spans.clone()),
        ] {
            request.session = Some(Session { idle_minutes });
            let compiled = compile(&request).unwrap().query;
            let reference = before(&compiled, idle_minutes);
            // Every selection at the default idle time for the rows
            // themselves; every eighth at the other idle times, and for the
            // requests built on those rows.
            let default = (idle_minutes - QUERY_TIME_30).abs() < f64::EPSILON;
            let step = match (name, default) {
                ("session rows", true) => 1,
                ("session rows", false) | (_, true) => 8,
                _ => continue,
            };
            for (selected, scope) in scopes.iter().step_by(step) {
                let mut request = compiled.clone();
                let mut reference = reference.clone();
                for query in [&mut request, &mut reference] {
                    query.nodes.clone_from(selected);
                    query.selection.clone_from(scope);
                }
                let actual = store.analyze(&identity, &nodes, &request).await.unwrap();
                let expected = store.analyze(&identity, &nodes, &reference).await.unwrap();
                let context = format!("{name} idle {idle_minutes} {selected:?} {scope:?}");
                assert_eq!(
                    serde_json::to_value(&actual.columns).unwrap(),
                    serde_json::to_value(&expected.columns).unwrap(),
                    "{context}"
                );
                assert_eq!(actual.rows, expected.rows, "{context}");
                assert_eq!(actual.truncated, expected.truncated, "{context}");
                assert_eq!(actual.warnings, expected.warnings, "{context}");
                assert_eq!(
                    actual.provenance.excluded_undated_messages,
                    expected.provenance.excluded_undated_messages,
                    "{context}"
                );
                assert_eq!(
                    actual.provenance.source_revision, expected.provenance.source_revision,
                    "{context}"
                );
                if name == "session rows" {
                    sessions += actual.rows.len();
                }
            }
        }
    }
    assert!(sessions > 200, "{sessions}");
    // The whole history at the default idle time: the exact-threshold gap
    // joins a session, the gap one millisecond longer splits one, and a chat
    // of one message is a session of no duration.
    let rows = store
        .analyze(
            &identity,
            &nodes,
            &compile(&recipes["session_rows"]).unwrap().query,
        )
        .await
        .unwrap();
    let of = |chat: &str, node: &str| -> Vec<(Scalar, Scalar)> {
        rows.rows
            .iter()
            .filter(|row| {
                row[1] == Scalar::Text(chat.into()) && row[9] == Scalar::Text(node.into())
            })
            .map(|row| (row[5].clone(), row[6].clone()))
            .collect()
    };
    assert_eq!(
        of("single", &identity.node_id),
        vec![(Scalar::Number(0.0), Scalar::Integer(1))]
    );
    let work = of("work", &identity.node_id);
    assert_eq!(work.len(), 3, "{work:?}");
    assert_eq!(work[0].1, Scalar::Integer(12));
    assert_eq!(of("ties", &identity.node_id).len(), 2);
    assert_eq!(of("forgotten", &identity.node_id), Vec::new());
    store.retire(&peer).await.unwrap();
    store.retire(&identity).await.unwrap();
}
