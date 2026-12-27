use super::{Fixture, json};
use serde_json::Value;

pub(super) const START: i64 = 1_767_225_600_000; // 2026-01-01 UTC
pub(super) const DAY: i64 = 86_400_000;
pub(super) const QUOTE: &str = "Yes, use Qdrant for the fixture.";

pub(super) struct Source {
    pub(super) chat_id: Value,
    pub(super) message_id: Value,
    pub(super) anchor: Value,
}

pub(super) async fn exercise(fixture: &mut Fixture<'_>) -> Source {
    let index = fixture.data("index", json!({"all_history":true})).await;
    assert_eq!(index["uploaded_sources"], 0, "{index}");
    assert_eq!(index["incomplete_scans"], 0, "{index}");
    fixture.malformed("index", json!({"full":"yes"})).await;

    let listed = fixture
        .data("list_chats", json!({"limit":1,"node":["machine"]}))
        .await;
    assert_eq!(listed["chats"].as_array().unwrap().len(), 1);
    let chat = &listed["chats"][0];
    assert_eq!(chat["node_id"], "machine");
    let chat_id = chat["chat_id"].clone();
    assert!(chat_id.is_string(), "{listed}");
    fixture
        .malformed("list_chats", json!({"limit":"one"}))
        .await;

    let found = fixture
        .data(
            "search",
            json!({
                "query":"Qdrant","intent":"exact-mention","unit":"messages","chat":[chat_id]
            }),
        )
        .await;
    assert_eq!(found["realized_mode"], "lexical");
    assert_eq!(found["results"].as_array().unwrap().len(), 1);
    assert_eq!(found["results"][0]["chat_id"], chat_id);
    let anchor = found["results"][0]["lookup"]["view"].clone();
    assert_eq!(anchor["shared"], "machine");
    let message_id = anchor["id"].clone();
    assert!(message_id.is_string(), "{found}");
    fixture.malformed("search", json!({"query":31})).await;

    let view = fixture.data("view", anchor.clone()).await;
    assert_eq!(view["messages"][0]["id"], message_id);
    assert!(
        view["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains(QUOTE)
    );
    fixture
        .malformed("view", json!({"id":message_id,"context":-1}))
        .await;

    attachments(fixture, &message_id).await;

    let query = fixture
        .data(
            "query_history",
            json!({
                "node":"machine",
                "request":{"target":"messages","filter":{"chat":chat_id},"group_by":"role"}
            }),
        )
        .await;
    assert_eq!(query["rows"], json!([{"group_key":"user","count":1}]));
    assert_eq!(query["columns"], json!(["group_key", "count"]));
    // The server refuses this with a role-filter usage error, but the
    // shared client does not forward that wording (see
    // Fixture::shared_error), so the boundary fixture asserts the generic
    // shared-index rejection current main actually returns.
    fixture
        .shared_error(
            "query_history",
            json!({
                "node":"machine",
                "request":{"target":"chats","filter":{"role":"user"}}
            }),
        )
        .await;

    let projects = fixture.data("projects", json!({"action":"list"})).await;
    assert!(projects["projects"].is_array(), "{projects}");
    fixture
        .usage("projects", json!({"action":"join"}), "needs identifier")
        .await;
    Source {
        chat_id,
        message_id,
        anchor,
    }
}

async fn attachments(fixture: &mut Fixture<'_>, message_id: &Value) {
    let attachments = fixture
        .data("list_attachments", json!({"message_id":message_id}))
        .await;
    assert_eq!(attachments["message_id"], *message_id);
    assert_eq!(attachments["attachments"].as_array().unwrap().len(), 1);
    assert_eq!(attachments["attachments"][0]["media_type"], "text/plain");
    fixture
        .malformed("list_attachments", json!({"message_id":true}))
        .await;

    let attachment_id = &attachments["attachments"][0]["id"];
    assert!(attachment_id.is_string());
    let retrieved = fixture
        .success(
            "get_attachment",
            json!({
                "message_id":message_id,"attachment_id":attachment_id
            }),
        )
        .await;
    assert_eq!(retrieved["structuredContent"], attachments);
    assert_eq!(retrieved["content"][1]["type"], "resource");
    assert_eq!(
        retrieved["content"][1]["resource"]["mimeType"],
        "text/plain"
    );
    assert_eq!(
        retrieved["content"][1]["resource"]["blob"],
        super::seed::BLOB
    );
    fixture
        .malformed("get_attachment", json!({"message_id":message_id}))
        .await;
}
