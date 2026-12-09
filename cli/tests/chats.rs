use super::service::Fixture;
use super::*;
use mash_model::{
    message_context::MessageContext, provider::Provider, role::Role, tools::Activity,
};
use mash_silver::{Chat, NormalizedMessage, SourceIdentity, subagent::Origin};
use serde_json::json;

fn chat(replied: bool) -> Chat {
    let rows = [
        ("message", Role::User, "configure logs"),
        ("reply", Role::Assistant, "use logrotate"),
    ];
    let messages = rows
        .into_iter()
        .take(if replied { 2 } else { 1 })
        .enumerate()
        .map(|(ordinal, (id, role, content))| NormalizedMessage {
            id: id.into(),
            ordinal: i64::try_from(ordinal).unwrap(),
            context: MessageContext::Linear,
            role,
            content: content.into(),
            dialogue_text: None,
            created_at: Some(3000),
            attachments: Vec::new(),
            tools: Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        })
        .collect::<Vec<_>>();
    Chat {
        id: "session".into(),
        provider: Provider::Codex,
        source: SourceIdentity::file("catalog-fixture"),
        claude_lineage: None,
        origin: Origin::default(),
        title_origin: Some(mash_silver::enrichment::Origin::SourceMetadata {
            field: mash_silver::enrichment::SourceField::ThreadTitle,
        }),
        timestamp_origins: Some(mash_silver::enrichment::Timestamps {
            created_at: Some(mash_silver::enrichment::TimestampOrigin::SourceMetadata {
                field: mash_silver::enrichment::TimestampField::ThreadCreatedAtMs,
                rule_version: mash_silver::enrichment::VERSION,
            }),
            updated_at: Some(mash_silver::enrichment::TimestampOrigin::SourceMetadata {
                field: mash_silver::enrichment::TimestampField::ThreadUpdatedAtMs,
                rule_version: mash_silver::enrichment::VERSION,
            }),
        }),
        project: None,
        repository: None,
        title: Some("cBioPortal migration".into()),
        created_at: Some(1000),
        updated_at: Some(3000),
        messages: messages.into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_lists_metadata_with_typed_filters_without_installed_models() {
    let fixture = Fixture::new().await;
    fixture.service.seed(&chat(false)).await;
    let arguments = [
        "list-chats",
        "--diagnostics",
        "--provider",
        "codex",
        "--title-contains",
        "CBIOportal",
        "--after",
        "2",
        "--before",
        "4",
        "--sort",
        "title",
        "--direction",
        "asc",
        "--limit",
        "1",
    ];
    let result = fixture.json(&arguments);
    assert_eq!(result["chats"][0]["chat_id"], "session");
    assert_eq!(result["chats"][0]["provider"], "codex");
    assert_eq!(result["chats"][0]["updated_at"], 3000);
    assert_eq!(result["next_offset"], Value::Null);
    assert_eq!(result["diagnostics"]["returned_results"], 1);
    assert!(result["diagnostics"]["elapsed_ms"].is_u64());
    assert!(!fixture.path().join("absent-models").exists());
    let output = fixture
        .command(&["list-chats", "--limit", "0"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert_eq!(error_kind(&output), "usage");
    fixture.cleanup().await;
}

/// S-001/S-002/S-003: list-chats rows name a message `view` accepts, a chat ID
/// or unknown ID is a typed not-found error with a non-zero exit, and help
/// describes the argument.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_view_reads_list_chats_lookup_and_rejects_chat_and_unknown_ids() {
    let fixture = Fixture::new().await;
    fixture.service.seed(&chat(false)).await;
    let listed = fixture.json(&["list-chats"]);
    assert_eq!(
        listed["chats"][0]["lookup"],
        json!({"view": {"id": "message", "shared":"machine"}})
    );
    let id = listed["chats"][0]["lookup"]["view"]["id"].as_str().unwrap();
    let viewed = fixture.json(&["view", id]);
    assert_eq!(viewed["messages"][0]["id"], "message");
    // R2 S-003: the default window names its chat and says nothing was cut.
    assert_eq!(viewed["chat_id"], "session", "{viewed}");
    assert_eq!(viewed["message_count"], 1, "{viewed}");
    assert_eq!(viewed["omitted_before"], 0, "{viewed}");
    assert_eq!(viewed["omitted_after"], 0, "{viewed}");
    assert!(viewed.get("notice").is_none(), "{viewed}");
    // Once the chat continues, the same default view says so.
    fixture.service.seed(&chat(true)).await;
    let viewed = fixture.json(&["view", id]);
    assert_eq!(viewed["messages"].as_array().unwrap().len(), 1, "{viewed}");
    assert_eq!(viewed["message_count"], 2, "{viewed}");
    assert_eq!(viewed["omitted_after"], 1, "{viewed}");
    let notice = viewed["notice"].as_str().unwrap();
    assert!(
        notice.contains("Showing 1 of this chat's 2 messages; 1 later message is not shown.")
            && notice.contains("`--context N`"),
        "{notice}"
    );
    let all = fixture.json(&["view", "reply", "--context", "1"]);
    assert_eq!(all["messages"].as_array().unwrap().len(), 2, "{all}");
    assert_eq!(all["omitted_before"], 0, "{all}");
    assert!(all.get("notice").is_none(), "{all}");
    for (id, expected) in [
        ("session", "identifies a chat"),
        ("no-such-thing", "no message with ID"),
    ] {
        let output = fixture
            .command(&["view", id, "--context", "10"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(13), "{id}");
        assert!(output.stdout.is_empty(), "{id}");
        assert_eq!(error_kind(&output), "not-found", "{id}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        let message = error["error"]["message"].as_str().unwrap();
        assert!(message.contains(expected), "{id}: {message}");
        if id == "session" {
            assert!(message.contains("\"message\""), "{message}");
        }
    }
    let output = Command::cargo_bin("mash")
        .unwrap()
        .args(["view", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("<MESSAGE_ID>"), "{help}");
    assert!(help.contains("lookup.view.id"), "{help}");
    assert!(help.contains("before and after"), "{help}");
    fixture.cleanup().await;
}
