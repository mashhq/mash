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
            source: None,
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
async fn cli_reference_filters_return_evidence_and_relations_without_models() {
    let fixture = Fixture::new().await;
    let mut source = chat(false);
    source.repository = Some("example/atlas".into());
    source.project = Some("/work/atlas".into());
    let mut messages = source.messages.inline().to_vec();
    messages[0].content = "commit abc1234 https://github.com/example/atlas/pull/42".into();
    source.messages = messages.into();
    fixture.service.seed(&source).await;
    for (kind, key) in [("commit", "ABC1234"), ("pull-request", "example/atlas#42")] {
        let result = fixture.json(&[
            "list-chats",
            "--reference-kind",
            kind,
            "--reference-key",
            key,
        ]);
        assert_eq!(result["chats"].as_array().unwrap().len(), 1);
        assert_eq!(result["chats"][0]["references"][0]["relation"], "mentioned");
        assert_eq!(result["chats"][0]["references"][0]["message_id"], "message");
    }
    let empty = fixture.json(&[
        "list-chats",
        "--reference-kind",
        "commit",
        "--reference-key",
        "0000000",
    ]);
    assert_eq!(empty["chats"], json!([]));
    let mcp = fixture.tool(
        fixture.path(),
        "list_chats",
        &json!({"reference_kind":"commit", "reference_key":"abc1234"}),
    );
    assert_eq!(
        mcp["structuredContent"]["chats"][0]["references"][0]["message_id"],
        "message"
    );
    assert_eq!(
        mcp["structuredContent"]["chats"][0]["references"][0]["relation"],
        "mentioned"
    );
    let invalid = fixture
        .command(&[
            "list-chats",
            "--reference-kind",
            "commit",
            "--reference-key",
            "abc",
        ])
        .output()
        .unwrap();
    assert_eq!(error_kind(&invalid), "usage");
    fixture.cleanup().await;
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
/// opens the chat at its first message, an unknown ID is a typed not-found
/// error with a non-zero exit, and help describes the argument.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_view_reads_list_chats_lookup_and_chat_ids_and_rejects_unknown_ids() {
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
    // A chat ID opens the chat at its first message, with the same window.
    let by_chat = fixture.json(&["view", "session", "--context", "1"]);
    assert_eq!(by_chat["id"], "session", "{by_chat}");
    assert_eq!(by_chat["messages"], all["messages"], "{by_chat}");
    assert_eq!(by_chat["messages"][0]["id"], "message", "{by_chat}");
    let output = fixture
        .command(&["view", "no-such-thing", "--context", "10"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(13));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert_eq!(error_kind(&output), "not-found");
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    let message = error["error"]["message"].as_str().unwrap();
    assert!(message.contains("no message or chat with ID"), "{message}");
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

fn git(directory: &std::path::Path, arguments: &[&str]) {
    let status = std::process::Command::new("git")
        .args(arguments)
        .current_dir(directory)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "git {arguments:?}");
}

/// A chat with one message in `folder`.
fn ran_in(id: &str, folder: &std::path::Path) -> Chat {
    let message = NormalizedMessage {
        source: None,
        id: format!("said-{id}"),
        ordinal: 0,
        context: MessageContext::Linear,
        role: Role::User,
        // Distinct, so search shows each chat rather than one with copies.
        content: format!("configure logs for {id}"),
        dialogue_text: None,
        created_at: Some(3000),
        attachments: Vec::new(),
        tools: Activity::default(),
        origin: mash_model::message_origin::MessageOrigin::Person,
    };
    Chat {
        id: id.into(),
        source: SourceIdentity::file(id),
        project: Some(folder.to_str().unwrap().into()),
        messages: vec![message].into(),
        ..chat(false)
    }
}

/// A worktree's chats belong to its main checkout's project: indexing
/// records the main checkout, and listing and word search select the chats
/// of a project by its name or key.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_lists_and_searches_a_project_with_its_worktree() {
    let fixture = Fixture::new().await;
    // A repository without a remote, so its chats name its folder, and a
    // linked worktree of it.
    let notes = fixture.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    let notes = std::fs::canonicalize(notes).unwrap();
    git(&notes, &["init", "-q", "--initial-branch", "main"]);
    git(
        &notes,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.test",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "start",
        ],
    );
    let topic = fixture.path().join("notes-topic");
    git(
        &notes,
        &[
            "worktree",
            "add",
            "-q",
            topic.to_str().unwrap(),
            "-b",
            "topic",
        ],
    );
    let topic = std::fs::canonicalize(topic).unwrap();
    let elsewhere = fixture.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    for (id, folder) in [("main", &notes), ("topic", &topic), ("other", &elsewhere)] {
        fixture.service.seed(&ran_in(id, folder)).await;
    }

    // Mash names a folder by its key (forward slashes, a Windows drive
    // lowercased, no `\\?\` prefix); Rust canonicalises differently there.
    let key = format!(
        "machine:{}",
        mash_model::project::folder(notes.to_str().unwrap()).unwrap()
    );
    for wanted in ["notes", key.as_str()] {
        let listed = fixture.json(&["list-chats", "--project", wanted]);
        let mut chats: Vec<(String, String, String)> = listed["chats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|chat| {
                (
                    chat["chat_id"].as_str().unwrap().to_owned(),
                    chat["project_key"].as_str().unwrap().to_owned(),
                    chat["project_name"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        chats.sort();
        assert_eq!(
            chats,
            [
                ("main".to_owned(), key.clone(), "notes".to_owned()),
                ("topic".to_owned(), key.clone(), "notes".to_owned()),
            ],
            "{wanted}: {listed}"
        );
        let found = fixture.json(&[
            "search",
            "configure logs",
            "--intent",
            "exact-mention",
            "--project",
            wanted,
        ]);
        let mut ids: Vec<&str> = found["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|result| result["chat_id"].as_str().unwrap())
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, ["main", "topic"], "{wanted}: {found}");
    }
    // An absolute folder is still exactly that working directory.
    let exact = fixture.json(&["list-chats", "--project", topic.to_str().unwrap()]);
    assert_eq!(exact["chats"].as_array().unwrap().len(), 1, "{exact}");
    assert_eq!(exact["chats"][0]["chat_id"], "topic");
    fixture.cleanup().await;
}
