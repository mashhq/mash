//! Sessions, spans and program fields as a write derives them, as the
//! scoped analytical relations and the builder read them, as a background
//! pass brings older chats up to date, and as a forget removes them.
use crate::history::{
    HistoryStore, analytics, replace_chat,
    tests::{chat, message},
};
use crate::{role::Role, shared::server::Identity, tools::Activity};
use analytics::Scalar;
use std::collections::BTreeMap;

const MINUTE: i64 = 60_000;

fn query(sql: &str) -> analytics::Query {
    analytics::Query {
        sql: sql.into(),
        nodes: None,
        selection: None,
        parameters: BTreeMap::new(),
        limits: analytics::Limits::default(),
    }
}

/// A prompt, a shell call that failed four seconds later, an answer, and a
/// second prompt forty minutes on, in a second session.
fn messages() -> Vec<crate::shared::protocol::MessageRecord> {
    let at = |minutes: i64, seconds: i64| Some(1_000_000 + minutes * MINUTE + seconds * 1000);
    let mut prompt = message("prompt", 0, Role::User);
    prompt.created_at = at(0, 0);
    let mut call = message("call", 1, Role::Assistant);
    call.created_at = at(0, 1);
    call.projection.clear();
    call.tools = Activity::call(
        Some("Bash"),
        Some("run"),
        Some(&serde_json::json!({"command": "cd /w && RUST_LOG=1 cargo test -p app"})),
    );
    let mut result = message("result", 2, Role::Tool);
    result.created_at = at(0, 5);
    result.projection.clear();
    result.content = r#"{"output":"1 failed","metadata":{"exit_code":101}}"#.into();
    result.tools = Activity::result(Some("run"), None);
    let mut answer = message("answer", 3, Role::Assistant);
    answer.created_at = at(0, 6);
    let mut later = message("later", 4, Role::User);
    later.created_at = at(40, 6);
    vec![prompt, call, result, answer, later]
}

async fn write(store: &HistoryStore, identity: &Identity) {
    let mut transaction = store.write(identity).await.unwrap();
    replace_chat(&mut transaction, identity, &chat(), &messages())
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

async fn rows(store: &HistoryStore, identity: &Identity) -> serde_json::Value {
    sqlx::query_scalar(
        "SELECT jsonb_build_object(
            'sessions',(SELECT jsonb_agg(to_jsonb(s)-'group_id'-'node_id' ORDER BY started_at) FROM mash.chat_sessions s WHERE group_id=$1),
            'spans',(SELECT jsonb_agg(to_jsonb(a)-'group_id'-'node_id' ORDER BY id) FROM mash.chat_activity_spans a WHERE group_id=$1),
            'programs',(SELECT jsonb_agg(jsonb_build_array(program,program_status,exit_status)) FROM mash.tool_activity WHERE group_id=$1),
            'versions',(SELECT jsonb_agg(jsonb_build_array(sessions_version,spans_version,programs_version)) FROM mash.chats WHERE group_id=$1))",
    )
    .bind(&identity.group_id)
    .fetch_one(&store.pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
#[expect(
    clippy::too_many_lines,
    reason = "one history walks every stage of the derivation in order"
)]
async fn postgres_activity_is_derived_scoped_measured_backfilled_and_forgotten() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&url, &reader)
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "activity");
    store.admit(&identity).await.unwrap();
    write(&store, &identity).await;
    let derived = rows(&store, &identity).await;
    assert_eq!(derived["sessions"][0]["messages"], 4);
    assert_eq!(derived["sessions"][0]["tool_calls"], 1);
    assert_eq!(derived["sessions"][0]["turns"], 1);
    assert_eq!(derived["sessions"][0]["busy_ms"], 4000);
    assert_eq!(derived["sessions"][0]["active_ms"], 6000);
    assert_eq!(derived["sessions"][1]["messages"], 1);
    assert_eq!(
        derived["programs"],
        serde_json::json!([["cargo", "named", 101]])
    );
    assert_eq!(derived["versions"], serde_json::json!([[1, 1, 1]]));
    let kinds: Vec<&str> = derived["spans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|span| span["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["agent", "tool"]);

    // Through the restricted reader's scoped relations.
    let allowed = [identity.node_id.clone()];
    let sessions = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT session_number,messages,busy_ms FROM sessions ORDER BY 1"),
        )
        .await
        .unwrap();
    assert_eq!(
        sessions.rows,
        vec![
            vec![
                Scalar::Integer(1),
                Scalar::Integer(4),
                Scalar::Integer(4000)
            ],
            vec![Scalar::Integer(2), Scalar::Integer(1), Scalar::Integer(0)],
        ]
    );
    // A session belongs to the period its start falls in, whole.
    let mut windowed = query("SELECT session_number,messages FROM sessions");
    windowed.selection = Some(analytics::QueryScope {
        start: Some(1_000_000),
        end: Some(1_000_000 + 3000),
        ..Default::default()
    });
    assert_eq!(
        store
            .analyze(&identity, &allowed, &windowed)
            .await
            .unwrap()
            .rows,
        vec![vec![Scalar::Integer(1), Scalar::Integer(4)]]
    );
    let programs = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT program,program_status,exit_status FROM tool_calls"),
        )
        .await
        .unwrap();
    assert_eq!(
        programs.rows,
        vec![vec![
            Scalar::Text("cargo".into()),
            Scalar::Text("named".into()),
            Scalar::Integer(101)
        ]]
    );
    let spans = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT kind,duration_ms,items FROM activity_spans WHERE kind='tool'"),
        )
        .await
        .unwrap();
    assert_eq!(
        spans.rows,
        vec![vec![
            Scalar::Text("tool".into()),
            Scalar::Integer(4000),
            Scalar::Integer(1)
        ]]
    );
    let other = crate::history::node_identity("other-group", &identity.node_id);
    for relation in ["sessions", "activity_spans"] {
        let rows = store
            .analyze(
                &other,
                &allowed,
                &query(&format!("SELECT * FROM {relation}")),
            )
            .await
            .unwrap()
            .rows;
        assert!(rows.is_empty(), "{relation}");
    }

    // The builder's measures over them.
    let request: analytics::builder::Request = serde_json::from_value(serde_json::json!({
        "version":1,"measures":[{"name":"sessions"},{"name":"active_minutes"},{"name":"busy_minutes"}]
    }))
    .unwrap();
    let measured = store
        .analyze_builder(&identity, &allowed, request)
        .await
        .unwrap()
        .result;
    assert_eq!(measured.rows[0][0], Scalar::Integer(2));
    assert_eq!(measured.rows[0][1], Scalar::Number(0.1));
    assert!(
        matches!(measured.rows[0][2], Scalar::Number(busy) if (busy - 4.0 / 60.0).abs() < 1e-12)
    );
    let request: analytics::builder::Request = serde_json::from_value(serde_json::json!({
        "version":1,"measures":[{"name":"shell_runs"},{"name":"failed_runs"}],"group_by":["program"]
    }))
    .unwrap();
    let by_program = store
        .analyze_builder(&identity, &allowed, request)
        .await
        .unwrap()
        .result;
    assert_eq!(
        by_program.rows,
        vec![vec![
            Scalar::Text("cargo".into()),
            Scalar::Integer(1),
            Scalar::Integer(1)
        ]]
    );

    // A chat derived before these rules: the background pass derives it
    // again, to the rows its write made, and then has nothing left.
    for statement in [
        "DELETE FROM mash.chat_sessions WHERE group_id=$1",
        "DELETE FROM mash.chat_activity_spans WHERE group_id=$1",
        "UPDATE mash.tool_activity SET program=NULL,program_status=NULL,exit_status=NULL,digest=NULL WHERE group_id=$1",
        "UPDATE mash.chats SET sessions_version=0,spans_version=0,programs_version=0 WHERE group_id=$1",
    ] {
        sqlx::query(statement)
            .bind(&identity.group_id)
            .execute(&store.pool)
            .await
            .unwrap();
    }
    assert!(store.backfill_activity().await.unwrap() >= 1);
    assert_eq!(rows(&store, &identity).await, derived);
    assert_eq!(store.backfill_activity().await.unwrap(), 0);

    store.forget(&identity, "chat").await.unwrap();
    let forgotten = rows(&store, &identity).await;
    for table in ["sessions", "spans", "programs"] {
        assert!(forgotten[table].is_null(), "{table}");
    }
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
#[expect(
    clippy::too_many_lines,
    reason = "each state of each field is shown on one history in turn"
)]
async fn postgres_coverage_counts_current_stale_and_missing_derivations() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&url, &reader)
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "coverage");
    store.admit(&identity).await.unwrap();
    write(&store, &identity).await;
    let allowed = [identity.node_id.clone()];
    // A query over a stored relation says how much of it is current.
    let sessions = store
        .analyze(&identity, &allowed, &query("SELECT count(*) FROM sessions"))
        .await
        .unwrap();
    assert_eq!(
        sessions.provenance.coverage,
        vec![analytics::FieldCoverage {
            field: "sessions".into(),
            chats: 1,
            current: 1,
            stale: 0,
            missing: 0,
            excluded: 0,
            failed: 0
        }]
    );
    let plain = store
        .analyze(&identity, &allowed, &query("SELECT count(*) FROM messages"))
        .await
        .unwrap();
    assert_eq!(plain.provenance.coverage, Vec::new());
    // An older rule's rows are stale, and none at all are missing.
    sqlx::query("UPDATE mash.derivation_versions SET version=2 WHERE name='sessions'")
        .execute(&store.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE mash.chats SET programs_version=0 WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
    let states = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT field,state FROM coverage ORDER BY field"),
        )
        .await
        .unwrap();
    let text = |value: &str| Scalar::Text(value.into());
    assert_eq!(
        states.rows,
        vec![
            vec![text("activity_spans"), text("current")],
            vec![text("annotations"), text("missing")],
            vec![text("chapter_notes"), text("missing")],
            vec![text("programs"), text("missing")],
            vec![text("references"), text("current")],
            vec![text("sessions"), text("stale")],
            vec![text("subjects"), text("missing")],
            vec![text("topic_hierarchy"), text("missing")],
            vec![text("topics"), text("missing")],
        ]
    );
    // An annotation reads as its latest row says: current for the chat as
    // it is, stale once the chat changes (or when written by version 1).
    sqlx::query("INSERT INTO mash.chat_annotations(group_id,node_id,chat_id,annotator,annotator_version,model,input_digest,prompt_digest,status,written_at) SELECT group_id,node_id,id,'chat_facets',2,'fixture',CASE WHEN fingerprint='' THEN 'none' ELSE fingerprint END,repeat('a',64),'ok',1 FROM mash.chats WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
    let annotated = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT state FROM coverage WHERE field='annotations'"),
        )
        .await
        .unwrap();
    let fingerprinted: bool =
        sqlx::query_scalar("SELECT fingerprint<>'' FROM mash.chats WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(
        annotated.rows,
        vec![vec![text(if fingerprinted { "current" } else { "stale" })]]
    );
    let programs = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT program FROM tool_calls"),
        )
        .await
        .unwrap();
    assert_eq!(programs.provenance.coverage[0].missing, 1);
    // Opening the service records its own rule versions again.
    let reopened = HistoryStore::open(&url).await.unwrap();
    let version: i32 =
        sqlx::query_scalar("SELECT version FROM mash.derivation_versions WHERE name='sessions'")
            .fetch_one(&reopened.pool)
            .await
            .unwrap();
    assert_eq!(version, super::SESSIONS_VERSION);
    store.forget(&identity, "chat").await.unwrap();
    let left = store
        .analyze(&identity, &allowed, &query("SELECT * FROM coverage"))
        .await
        .unwrap();
    assert_eq!(left.rows, Vec::<Vec<Scalar>>::new());
    store.retire(&identity).await.unwrap();
}
