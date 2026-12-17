//! A memory's evidence is checked against its own messages, found by key:
//! reading one memory never visits the rest of the history, whatever else
//! the database holds and whichever join the planner prefers (mash-db0y).
use super::{apply, cite, note, read, store, text};
use crate::{
    history::{
        HistoryStore, replace_chat,
        tests::{chat, message},
    },
    records::{Change, Citation, DuplicatePolicy, EvidenceUse, NoteState, Scope},
    role::Role,
    shared::server::Identity,
};
use sqlx::{AssertSqlSafe, types::Json};
use std::time::{Duration, Instant};

/// About the history a year of daily use leaves on one machine.
const MESSAGES: i64 = 12_000;
/// Memories the other group saved from it, each citing one message.
const CITED: i64 = 300;

/// The scans in `plan` of the relations holding every message.
fn message_scans(plan: &serde_json::Value, found: &mut Vec<String>) {
    match plan {
        serde_json::Value::Object(fields) => {
            let relation = fields.get("Relation Name").and_then(|v| v.as_str());
            let node = fields.get("Node Type").and_then(|v| v.as_str());
            if let (Some(relation @ ("messages" | "message_payloads")), Some(node)) =
                (relation, node)
            {
                found.push(format!("{node} on {relation}"));
            }
            for value in fields.values() {
                message_scans(value, found);
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                message_scans(value, found);
            }
        }
        _ => {}
    }
}

/// Another group's large chat and the memories it saved from it, written
/// after the tables were analyzed: the statistics describe a far smaller
/// history until autovacuum catches up.
async fn large_history(store: &HistoryStore, identity: &Identity) -> Identity {
    let other = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "volume".into(),
        ..identity.clone()
    };
    store.admit(&other).await.unwrap();
    sqlx::query("ANALYZE mash.messages, mash.message_payloads, mash.record_evidence")
        .execute(&store.pool)
        .await
        .unwrap();
    let rows = (0..MESSAGES)
        .map(|ordinal| {
            let role = if ordinal % 2 == 0 {
                Role::User
            } else {
                Role::Assistant
            };
            message(&format!("large-{ordinal}"), ordinal, role)
        })
        .collect::<Vec<_>>();
    let mut transaction = store.write(&other).await.unwrap();
    replace_chat(&mut transaction, &other, &chat(), &rows)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    // The other group remembers a few hundred things from its chat.
    for index in 0..CITED {
        let cited = format!("large-{}", index * (MESSAGES / CITED));
        apply(
            store,
            &other,
            &format!("remember-{index}"),
            Change::Create {
                scope: Scope::Personal,
                body: note(&format!("Large {index}"), NoteState::Active),
                evidence: vec![Citation {
                    quote: format!("content {cited}"),
                    message_id: cited,
                    session_id: None,
                    purpose: EvidenceUse::Endorsement,
                    expected_fingerprint: None,
                }],
                on_duplicate: DuplicatePolicy::Report,
            },
        )
        .await;
    }
    other
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_one_memory_reads_its_evidence_by_key_beside_a_large_history() {
    let (store, identity) = store().await;
    let nodes = [identity.node_id.clone()];
    apply(
        &store,
        &identity,
        "remember",
        Change::Create {
            scope: Scope::Personal,
            body: note("Probe evidence by key", NoteState::Active),
            evidence: vec![
                cite("message-0", EvidenceUse::Endorsement),
                cite("codex-1", EvidenceUse::Context),
            ],
            on_duplicate: DuplicatePolicy::Report,
        },
    )
    .await;
    let other = large_history(&store, &identity).await;

    // The query a read of `memories` runs, with the planner's own choice,
    // without nested loops (as the executor plans queries over sessions) and
    // with only nested loops (as a misestimate leaves it): every message and
    // payload is reached through its key.
    let context = serde_json::json!({"nodes": nodes});
    let statement = format!(
        "EXPLAIN (ANALYZE,FORMAT JSON) {} SELECT body FROM mash_query_data_memories",
        crate::history::analytics::SCOPE
    );
    for disabled in [
        &[][..],
        &["enable_nestloop"],
        &["enable_hashjoin", "enable_mergejoin"],
    ] {
        let mut session = store
            .analytics_session(&identity.group_id, &nodes, 10_000)
            .await
            .unwrap();
        for setting in disabled {
            sqlx::query("SELECT set_config($1,'off',true)")
                .bind(setting)
                .execute(session.connection())
                .await
                .unwrap();
        }
        let plan: Json<serde_json::Value> = sqlx::query_scalar(AssertSqlSafe(statement.clone()))
            .bind(&identity.group_id)
            .bind(Json(&context))
            .fetch_one(session.connection())
            .await
            .unwrap();
        let mut scans = Vec::new();
        message_scans(&plan.0, &mut scans);
        assert!(!scans.is_empty(), "{disabled:?}: {}", plan.0);
        assert!(
            scans.iter().all(|scan| scan.starts_with("Index")),
            "{disabled:?}: {scans:?}"
        );
        let milliseconds = plan.0[0]["Execution Time"].as_f64().unwrap();
        assert!(milliseconds < 500.0, "{disabled:?}: {milliseconds} ms");
        session.finish().await.unwrap();
    }
    let started = Instant::now();
    assert_eq!(
        read(&store, &identity, &nodes, "SELECT body FROM memories").await,
        [[text("Probe evidence by key")]]
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    store.retire(&other).await.unwrap();
    store.retire(&identity).await.unwrap();
}
