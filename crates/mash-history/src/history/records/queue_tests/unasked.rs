//! "Not asked for in 90 days": which records the queue names from the read
//! signal, and that it names none when the usage log cannot tell.
use super::*;

const DAY: i64 = 24 * 60 * 60 * 1000;

fn now() -> i64 {
    super::super::now().unwrap()
}

/// Save an established note and date its revision `days` ago.
async fn aged(store: &HistoryStore, identity: &Identity, statement: &str, days: i64) -> String {
    let id = save(store, identity, statement, body(statement)).await.id;
    sqlx::query("UPDATE mash.record_revisions SET recorded_at=$4 WHERE group_id=$1 AND node_id=$2 AND record_id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&id)
        .bind(now() - days * DAY)
        .execute(&store.pool)
        .await
        .unwrap();
    id
}

/// One answered read in the usage log, `days` ago, naming `record` if given.
async fn read(
    store: &HistoryStore,
    identity: &Identity,
    days: i64,
    operation: &str,
    (caller, client): (Option<&str>, Option<&str>),
    record: Option<&str>,
) {
    let results = record.map_or_else(
        || serde_json::json!([]),
        |record| serde_json::json!([{"node": identity.node_id, "record": record}]),
    );
    sqlx::query("INSERT INTO mash.usage_events(group_id,node_id,occurred_at,operation,caller,client,outcome,results,latency_ms) VALUES($1,$2,$3,$4,$5,$6,'ok',$7,1)")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(now() - days * DAY)
        .bind(operation)
        .bind(caller)
        .bind(client)
        .bind(results)
        .execute(&store.pool)
        .await
        .unwrap();
}

/// The statements the queue calls unasked for, sorted.
async fn unasked(store: &HistoryStore, identity: &Identity) -> Vec<String> {
    let found = queue(store, identity).await;
    let mut statements: Vec<String> = items(&found)
        .into_iter()
        .filter(|(reason, _)| *reason == Reason::Unasked90Days)
        .flat_map(|(_, statements)| statements)
        .collect();
    statements.sort();
    statements
}

const AGENT: (Option<&str>, Option<&str>) = (Some("mcp"), Some("claude-code"));

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_queue_names_old_established_records_no_agent_asked_for() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let server = machine(&store, &group, "server").await;
    // The log reaches back past the 90 days.
    read(&store, &laptop, 200, "search", AGENT, None).await;

    aged(&store, &laptop, "Never read", 200).await;
    let recalled = aged(&store, &laptop, "Recalled last week", 200).await;
    read(&store, &laptop, 7, "recall_records", AGENT, Some(&recalled)).await;
    let long_ago = aged(&store, &laptop, "Recalled long ago", 200).await;
    read(&store, &laptop, 120, "get_record", AGENT, Some(&long_ago)).await;
    // A hook's injection and the dashboard's own reads are not an agent asking.
    let shown = aged(&store, &laptop, "Only shown", 200).await;
    let hook = (Some("hook"), Some("mash-recall-hook"));
    read(&store, &laptop, 3, "recall_records", hook, Some(&shown)).await;
    read(
        &store,
        &laptop,
        2,
        "list_records",
        (Some("dashboard"), None),
        Some(&shown),
    )
    .await;
    // Another machine's agent asking counts for the record wherever it lives.
    let elsewhere = aged(&store, &server, "Asked for from the laptop", 200).await;
    sqlx::query("INSERT INTO mash.usage_events(group_id,node_id,occurred_at,operation,caller,client,outcome,results,latency_ms) VALUES($1,'laptop',$2,'list_records','mcp','codex','ok',$3,1)")
        .bind(&group)
        .bind(now() - 5 * DAY)
        .bind(serde_json::json!([{"node": "server", "record": elsewhere}]))
        .execute(&store.pool)
        .await
        .unwrap();
    // The person confirmed this one a month ago.
    let confirmed = aged(&store, &laptop, "Confirmed last month", 200).await;
    sqlx::query("INSERT INTO mash.record_confirmations(group_id,node_id,record_id,revision,message_id,confirmed_at) VALUES($1,'laptop',$2,1,'person',$3)")
        .bind(&group)
        .bind(&confirmed)
        .bind(now() - 30 * DAY)
        .execute(&store.pool)
        .await
        .unwrap();
    // Too young to say, and never the person's to settle this way.
    aged(&store, &laptop, "Saved last month", 30).await;
    save(&store, &laptop, "unsure", candidate("Unconfirmed and old")).await;
    sqlx::query("UPDATE mash.record_revisions SET recorded_at=recorded_at-200*86400000::bigint WHERE group_id=$1 AND display_body->>'review'='candidate'")
        .bind(&group)
        .execute(&store.pool)
        .await
        .unwrap();

    assert_eq!(
        unasked(&store, &laptop).await,
        ["Never read", "Only shown", "Recalled long ago"]
    );
    // The same queue from any machine, and the candidate keeps its own reason.
    let found = queue(&store, &server).await;
    assert_eq!(found.total, 4);
    assert_eq!(
        items(&found)[0],
        (Reason::Unconfirmed, vec!["Unconfirmed and old".to_owned()])
    );
    // Asking for one takes it out.
    let never = found.items[1..]
        .iter()
        .find(|item| item.records[0].record.revisions[0].body.statement == "Never read")
        .map(|item| item.records[0].record.id.clone())
        .unwrap();
    read(&store, &laptop, 0, "get_record", AGENT, Some(&never)).await;
    assert_eq!(
        unasked(&store, &laptop).await,
        ["Only shown", "Recalled long ago"]
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_queue_calls_nothing_unasked_until_the_usage_log_covers_90_days() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    aged(&store, &laptop, "Old and never read", 200).await;
    // No log at all: recording is off, or nothing was ever read.
    assert_eq!(unasked(&store, &laptop).await, [""; 0]);
    // A log that began a month ago says nothing about the two before it.
    read(&store, &laptop, 30, "search", AGENT, None).await;
    assert_eq!(unasked(&store, &laptop).await, [""; 0]);
    assert_eq!(queue(&store, &laptop).await.total, 0);
    // Another group's long log is not this group's.
    let other = crate::history::token().unwrap();
    let stranger = machine(&store, &other, "laptop").await;
    read(&store, &stranger, 200, "search", AGENT, None).await;
    assert_eq!(unasked(&store, &laptop).await, [""; 0]);
    // Pruned hourly at a 90-day retention, a full log starts just inside the
    // window; it still covers it.
    sqlx::query("UPDATE mash.usage_events SET occurred_at=$2 WHERE group_id=$1")
        .bind(&group)
        .bind(now() - 90 * DAY + 60 * 60 * 1000)
        .execute(&store.pool)
        .await
        .unwrap();
    assert_eq!(unasked(&store, &laptop).await, ["Old and never read"]);
}
