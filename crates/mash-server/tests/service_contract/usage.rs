//! The usage log through the production process: a client from one protocol
//! back, which names no caller, reads exactly as before and is recorded
//! without one; a client that names itself is recorded as it said; an
//! unreadable caller is ignored, never refused. Forgetting the chat removes
//! every event that named it, and clearing removes the group's log.
use super::*;
use mash_app::analytics::{Limits, Query, ResultSet, Scalar};
use mash_model::caller::{CLIENT_HEADER, CLIENT_VERSION_HEADER, KIND_HEADER, SESSION_HEADER};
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
        "SELECT operation,caller,client,client_version,mash_version,caller_session,query,outcome,result_count
         FROM usage ORDER BY id",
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
    let version = text(mash_app::shared::client::window::VERSION);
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
        .json(&json!({"node_id":"first", "chat_id":"conversation", "offset":0, "limit":10}))
        .send()
        .await
        .unwrap();
    assert_eq!(named.status(), StatusCode::OK);
    let unreadable = service
        .request(reqwest::Method::POST, "chats", FIRST)
        .header(KIND_HEADER, "not a kind")
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(unreadable.status(), StatusCode::OK);

    assert_eq!(events(&service, 3).await, recorded());
    // Another group's machine sees none of them.
    let other: ResultSet = service
        .json(
            "analytics/query",
            OTHER,
            &query("SELECT count(*) FROM usage"),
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
            &query("SELECT count(*) FROM usage"),
        )
        .await;
    assert_eq!(left.rows, vec![vec![Scalar::Integer(0)]]);

    // A read after it is recorded, and clearing deletes the group's log.
    let _: Value = service.json("chats", FIRST, &json!({})).await;
    events(&service, 1).await;
    let cleared: Value = service.json("usage/clear", SECOND, &json!({})).await;
    assert_eq!(cleared["deleted"], 1);
    service.cleanup().await;
}
