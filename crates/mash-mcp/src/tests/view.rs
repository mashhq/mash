use super::*;

async fn call(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ()>,
    tool: &'static str,
    arguments: serde_json::Value,
) -> rmcp::model::CallToolResult {
    client
        .call_tool(
            CallToolRequestParams::new(tool).with_arguments(arguments.as_object().unwrap().clone()),
        )
        .await
        .unwrap()
}

/// S-002: a listed chat carries the `view` arguments for its first message.
#[tokio::test]
async fn sdk_list_chats_rows_carry_a_first_message_view_lookup() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = super::view_fixture::start(directory.path()).await;
    let client = fixture.client().await;
    let listed = call(&client, "list_chats", json!({})).await;
    assert_ne!(listed.is_error, Some(true), "{listed:?}");
    let body = listed.structured_content.unwrap();
    let rows = body["chats"].as_array().unwrap();
    let row = |id: &str| rows.iter().find(|row| row["chat_id"] == id).unwrap();
    assert_eq!(
        row("log-rotation")["lookup"],
        json!({"view": {"id": "first-message", "shared": "machine"}})
    );
    assert!(row("log-rotation").get("first_message_id").is_none());
    assert!(row("empty-chat").get("lookup").is_none());
    let viewed = call(
        &client,
        "view",
        row("log-rotation")["lookup"]["view"].clone(),
    )
    .await;
    assert_ne!(viewed.is_error, Some(true), "{viewed:?}");
    // R2 S-003: the default window says the chat continues.
    let body = viewed.structured_content.clone().unwrap();
    assert_eq!(body["messages"][0]["id"], "first-message");
    assert_eq!(body["messages"].as_array().unwrap().len(), 1, "{body}");
    assert_eq!(body["chat_id"], "log-rotation", "{body}");
    assert_eq!(body["message_count"], 2, "{body}");
    assert_eq!(body["omitted_before"], 0, "{body}");
    assert_eq!(body["omitted_after"], 1, "{body}");
    let notice = body["notice"].as_str().unwrap();
    assert!(
        notice.starts_with("Showing 1 of this chat's 2 messages; 1 later message is not shown."),
        "{notice}"
    );
    let text = viewed
        .content
        .iter()
        .filter_map(|content| content.as_text())
        .map(|text| text.text.as_str())
        .collect::<String>();
    assert!(text.contains("omitted after: 1"), "{text}");
    assert!(text.contains("Notice: Showing 1 of"), "{text}");
    let whole = call(
        &client,
        "view",
        json!({"id": "second-message", "context": 1}),
    )
    .await;
    let whole = whole.structured_content.unwrap();
    assert_eq!(whole["messages"].as_array().unwrap().len(), 2, "{whole}");
    assert_eq!(whole["omitted_before"], 0, "{whole}");
    assert_eq!(whole["omitted_after"], 0, "{whole}");
    assert!(whole.get("notice").is_none(), "{whole}");
    let extended = call(&client, "list_chats", json!({"detail": "extended"})).await;
    let extended = extended.structured_content.unwrap();
    assert!(
        extended["chats"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["lookup"]
                == json!({"view": {"id": "first-message", "shared": "machine"}}))
    );
}

/// A chat ID opens the chat at its first message, as that message's own ID
/// does; an empty chat and an unknown ID are typed not-found errors, never
/// empty success.
#[tokio::test]
async fn sdk_view_opens_a_chat_id_and_rejects_empty_and_unknown_ids() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = super::view_fixture::start(directory.path()).await;
    let client = fixture.client().await;
    let by_chat = call(&client, "view", json!({"id": "log-rotation", "context": 1})).await;
    assert_ne!(by_chat.is_error, Some(true), "{by_chat:?}");
    let by_chat = by_chat.structured_content.unwrap();
    let by_message = call(
        &client,
        "view",
        json!({"id": "first-message", "context": 1}),
    )
    .await;
    let by_message = by_message.structured_content.unwrap();
    assert_eq!(by_chat["id"], "log-rotation", "{by_chat}");
    assert_eq!(by_chat["messages"], by_message["messages"], "{by_chat}");
    assert_eq!(by_chat["messages"][0]["id"], "first-message", "{by_chat}");
    assert_eq!(by_chat["chat_id"], "log-rotation", "{by_chat}");
    for (id, expected) in [
        ("empty-chat", "retains no messages"),
        ("no-such-thing", "no message or chat with ID"),
    ] {
        let result = call(&client, "view", json!({"id": id, "context": 10})).await;
        assert_eq!(result.is_error, Some(true), "{id}: {result:?}");
        let error = &result.structured_content.unwrap()["error"];
        assert_eq!(error["kind"], "not-found", "{id}");
        assert_eq!(error["retryable"], false, "{id}");
        let message = error["message"].as_str().unwrap();
        assert!(message.contains(expected), "{id}: {message}");
    }
}

/// Search failure stays explicit while independently available history reads work.
#[tokio::test]
async fn sdk_search_service_failure_does_not_fall_back_to_local_history() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = super::view_fixture::start(directory.path()).await;
    let client = fixture.client().await;
    for query in ["second text", "absentword"] {
        let searched = call(&client, "search", json!({"query": query})).await;
        assert_eq!(searched.is_error, Some(true), "{searched:?}");
        let body = searched.structured_content.unwrap();
        assert!(body.get("results").is_none(), "{body}");
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains("unavailable"),
            "{body}"
        );
    }
    let listed = call(&client, "list_chats", json!({})).await;
    assert_ne!(listed.is_error, Some(true), "{listed:?}");
    let viewed = call(&client, "view", json!({"id": "first-message"})).await;
    assert_ne!(viewed.is_error, Some(true), "{viewed:?}");
    assert!(!directory.path().join("index.sqlite3").exists());
}

/// An empty service is a valid result before the first upload.
#[tokio::test]
async fn sdk_reads_before_the_first_upload_return_empty_service_results() {
    let directory = tempfile::tempdir().unwrap();
    let router = axum::Router::new()
        .route(
            "/v1/chats",
            axum::routing::post(|| async {
                axum::Json(crate::chat_catalog::Page {
                    chats: Vec::new(),
                    next_offset: None,
                })
            }),
        )
        .route(
            "/v1/search",
            axum::routing::post(|| async {
                axum::Json(crate::shared::protocol::Candidates {
                    lexical: Vec::new(),
                    semantic: Vec::new(),
                    documents: Vec::new(),
                })
            }),
        );
    let fixture = service::Fixture::start(directory.path(), router, "").await;
    let client = fixture.client().await;
    for (tool, arguments, field) in [
        ("list_chats", json!({}), "chats"),
        (
            "search",
            json!({"query": "rotation", "intent": "exact-mention"}),
            "results",
        ),
    ] {
        let result = call(&client, tool, arguments).await;
        assert_ne!(result.is_error, Some(true), "{tool}: {result:?}");
        let body = result.structured_content.unwrap();
        assert_eq!(body[field], json!([]), "{tool}: {body}");
    }
    assert!(!directory.path().join("index.sqlite3").exists());
}
