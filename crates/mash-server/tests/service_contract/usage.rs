//! The usage log through the production process: a client from one protocol
//! back, which names no caller, reads exactly as before and is recorded
//! without one; a client that names itself is recorded as it said; an
//! unreadable caller is ignored, never refused. Forgetting the chat removes
//! every event that named it, and clearing removes the group's log. A recall
//! that returns another machine's record names that machine, not the asker.
//! An analytics request is recorded by what it read and its window, never
//! its text; it names no chat, so a forget keeps it.
use super::*;
use mash_history::history::analytics::{Limits, Query, ResultSet, Scalar};
use mash_model::caller::{
    CALL_HEADER, CLIENT_HEADER, CLIENT_VERSION_HEADER, KIND_HEADER, SESSION_HEADER,
};
use mash_model::service_protocol::{OLDEST_CLIENT, PROTOCOL_HEADER, VERSION_HEADER};
use serde_json::{Value, json};

fn query(sql: &str) -> Query {
    Query {
        nodes: None,
        selection: None,
        sql: sql.into(),
        parameters: std::collections::BTreeMap::new(),
        limits: Limits::default(),
    }
}

/// The group's events, oldest first, once there are `expected` of them: the
/// writer records them after each answer.
async fn events(service: &Service, expected: usize) -> Vec<Vec<Scalar>> {
    let request = query(
        "SELECT operation,caller,client,client_version,mash_version,caller_session,query,outcome,result_count,call_id
         FROM usage WHERE operation NOT LIKE 'analytics%' ORDER BY id",
    );
    for _ in 0..100 {
        let result: ResultSet = service.json("analytics/query", FIRST, &request).await;
        if result.rows.len() >= expected {
            return result.rows;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the usage log did not reach {expected} events");
}

/// The three reads, as the log records them: the older client's search
/// without a caller, the named chat page, and the unreadable caller's list.
fn recorded() -> Vec<Vec<Scalar>> {
    let version = text(mash_protocol::shared::client::window::VERSION);
    vec![
        vec![
            text("search"),
            Scalar::Null,
            Scalar::Null,
            Scalar::Null,
            text("0.4.9"),
            Scalar::Null,
            text("canonical"),
            text("ok"),
            Scalar::Integer(1),
            Scalar::Null,
        ],
        vec![
            text("read_chat"),
            text("mcp"),
            text("claude-code"),
            text("2.1.0"),
            version.clone(),
            text("calling-chat"),
            Scalar::Null,
            text("ok"),
            Scalar::Integer(3),
            text("local-call-example"),
        ],
        vec![
            text("list_chats"),
            Scalar::Null,
            Scalar::Null,
            Scalar::Null,
            version,
            Scalar::Null,
            Scalar::Null,
            text("ok"),
            Scalar::Integer(1),
            Scalar::Null,
        ],
    ]
}

fn text(value: &str) -> Scalar {
    Scalar::Text(value.into())
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_usage_log_records_every_client_and_forgets_with_the_chat() {
    let service = Service::start();
    ingestion::seed(&service).await;
    let search =
        json!({"query":"canonical", "intent":"exact-mention", "vector":[], "generation":""});

    // One protocol back, naming no caller: served as before.
    let older = reqwest::Client::new()
        .post(format!("{}/v1/search", service.url()))
        .bearer_auth(FIRST)
        .header(PROTOCOL_HEADER, OLDEST_CLIENT)
        .header(VERSION_HEADER, "0.4.9")
        .json(&search)
        .send()
        .await
        .unwrap();
    assert_eq!(older.status(), StatusCode::OK);
    let found: Value = older.json().await.unwrap();
    assert!(
        found["lexical"]
            .as_array()
            .is_some_and(|hits| !hits.is_empty()),
        "{found}"
    );

    let named = service
        .request(reqwest::Method::POST, "chat", FIRST)
        .header(KIND_HEADER, "mcp")
        .header(CLIENT_HEADER, "claude-code")
        .header(CLIENT_VERSION_HEADER, "2.1.0")
        .header(SESSION_HEADER, "calling-chat")
        .header(CALL_HEADER, "local-call-example")
        .json(&json!({"node_id":"first", "chat_id":"conversation", "offset":0, "limit":10}))
        .send()
        .await
        .unwrap();
    assert_eq!(named.status(), StatusCode::OK);
    let unreadable = service
        .request(reqwest::Method::POST, "chats", FIRST)
        .header(KIND_HEADER, "not a kind")
        .header(CALL_HEADER, "x".repeat(mash_model::caller::MAX_VALUE + 1))
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(unreadable.status(), StatusCode::OK);

    assert_eq!(events(&service, 3).await, recorded());
    // Reading the log is itself an analytics request: logged by the
    // relations it read, without its statement, once the writer has it.
    let mut analytics: Option<ResultSet> = None;
    for _ in 0..100 {
        let read: ResultSet = service
            .json(
                "analytics/query",
                FIRST,
                &query(
                    "SELECT parameters,outcome,query FROM usage WHERE operation='analytics_query' ORDER BY id LIMIT 1",
                ),
            )
            .await;
        if !read.rows.is_empty() {
            analytics = Some(read);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let analytics = analytics.expect("the log records analytics requests");
    let Scalar::Text(parameters) = &analytics.rows[0][0] else {
        panic!("parameters are text: {analytics:?}")
    };
    let parameters: Value = serde_json::from_str(parameters).unwrap();
    assert_eq!(
        parameters,
        json!({"kind":"sql","tables":["usage"],"window":"all","narrowed":false})
    );
    assert_eq!(analytics.rows[0][1..], [text("ok"), Scalar::Null]);
    // Another group's machine sees none of them.
    let other: ResultSet = service
        .json(
            "analytics/query",
            OTHER,
            &query("SELECT count(*) FROM usage WHERE operation NOT LIKE 'analytics%'"),
        )
        .await;
    assert_eq!(other.rows, vec![vec![Scalar::Integer(0)]]);

    // Every event named the chat, so forgetting it leaves none.
    let forgotten: Value = service
        .json("forget", FIRST, &json!({"id":"conversation"}))
        .await;
    assert_eq!(forgotten["forgotten"], true);
    let left: ResultSet = service
        .json(
            "analytics/query",
            FIRST,
            &query("SELECT count(*) FROM usage WHERE operation NOT LIKE 'analytics%'"),
        )
        .await;
    assert_eq!(left.rows, vec![vec![Scalar::Integer(0)]]);

    // A read after it is recorded, and clearing deletes the group's log.
    let _: Value = service.json("chats", FIRST, &json!({})).await;
    events(&service, 1).await;
    let cleared: Value = service.json("usage/clear", SECOND, &json!({})).await;
    assert!(
        cleared["deleted"]
            .as_u64()
            .is_some_and(|deleted| deleted > 1)
    );
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_usage_log_names_the_machine_that_saved_a_recalled_record() {
    use mash_storage::records::{self, Scope, recall};
    let service = Service::start();
    ingestion::seed(&service).await;
    // The first machine saves a personal record; the second recalls it.
    let saved: records::Receipt = service
        .json("records/mutate", FIRST, &memory::creation())
        .await;
    let request = recall::Request {
        scope: Scope::Personal,
        query: Some("complete history".into()),
        file: None,
        include_personal: true,
        include_review: false,
        limit: None,
        byte_budget: None,
        machines: recall::Machines::Group,
        format: recall::Format::Records,
    };
    let found: recall::Response = service.json("records/recall", SECOND, &request).await;
    assert_eq!(found.records.len(), 1, "{found:?}");
    assert_eq!(found.records[0].node_id.as_deref(), Some("first"));

    let references = query(
        "SELECT u.node AS asked_by,r.node AS saved_on,r.record_id,r.rank FROM usage u
         JOIN usage_results r ON (r.usage_source_id,r.usage_id)=(u.source_id,u.id)
         WHERE u.operation='recall_records'",
    );
    let mut rows = Vec::new();
    for _ in 0..100 {
        let result: ResultSet = service.json("analytics/query", SECOND, &references).await;
        rows = result.rows;
        if !rows.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    // Asked by the second machine, about a record on the first.
    assert_eq!(
        rows,
        vec![vec![
            text("second"),
            text("first"),
            text(&saved.record_id),
            Scalar::Integer(0),
        ]]
    );
    // The same read is the record's read signal: in the view, and on the
    // record when a lookup asks for it, on whichever machine asks.
    let signal: ResultSet = service
        .json(
            "analytics/query",
            FIRST,
            &query("SELECT node,machine,record_id,tool,asked,opened FROM memory_reads"),
        )
        .await;
    assert_eq!(
        signal.rows,
        vec![vec![
            text("second"),
            text("first"),
            text(&saved.record_id),
            text("recall"),
            Scalar::Boolean(true),
            Scalar::Boolean(false),
        ]]
    );
    let lookup = json!({ "id": saved.record_id, "node_id": "first" });
    let mut counted = lookup.clone();
    counted["reads"] = json!(true);
    let record: records::Record = service.json("record", SECOND, &counted).await;
    let reads = record.reads.unwrap();
    assert_eq!((reads.asked, reads.injected), (1, 0));
    assert!(reads.last_asked_at.is_some());
    // The answer says the service keeps a log and since when it counts, so a
    // record nobody read is told apart from a service with no log.
    assert_eq!(reads.recording, Some(true));
    assert!(
        reads
            .since
            .is_some_and(|since| Some(since) <= reads.last_asked_at)
    );
    let plain: Value = service.json("record", SECOND, &lookup).await;
    assert_eq!(plain.get("reads"), None);

    index_listing_is_no_read(&service, request).await;
    service.cleanup().await;
}

/// Listing the index is recorded in the usage log but reads no record.
async fn index_listing_is_no_read(
    service: &Service,
    request: mash_storage::records::recall::Request,
) {
    use mash_storage::records::recall;
    // Listing the index, as `mash status` does, is recorded but asks for no
    // record: it adds no read to the signal and is not a miss.
    let index = recall::Request {
        query: None,
        format: recall::Format::Index,
        ..request
    };
    let listed: recall::Response = service.json("records/recall", SECOND, &index).await;
    assert_eq!(listed.index.unwrap().lines.len(), 1);
    let recalls = query("SELECT count(*) FROM usage WHERE operation='recall_records'");
    for _ in 0..100 {
        let result: ResultSet = service.json("analytics/query", SECOND, &recalls).await;
        if result.rows == vec![vec![Scalar::Integer(2)]] {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let result: ResultSet = service.json("analytics/query", SECOND, &recalls).await;
    assert_eq!(result.rows, vec![vec![Scalar::Integer(2)]]);
    let signal: ResultSet = service
        .json(
            "analytics/query",
            FIRST,
            &query("SELECT count(*) FROM memory_reads WHERE tool='recall' UNION ALL SELECT count(*) FROM memory_misses"),
        )
        .await;
    assert_eq!(
        signal.rows,
        vec![vec![Scalar::Integer(1)], vec![Scalar::Integer(0)]]
    );
}
