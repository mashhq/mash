//! `mash status` reports the project's saved memory and how much of the
//! session index's budget it uses.
use super::fixtures::chat;
use super::{Fixture, Value};
use mash_model::{message_context::MessageContext, role::Role, tools::Activity};
use mash_silver::{Chat, NormalizedMessage};
use serde_json::json;

const ORIGIN: &str = "https://example.test/project.git";
/// The same repository after it moved to another owner, as SSH spells it.
const MOVED: &str = "git@example.test:moved/Project.git";

/// A chat in the project's repository and checkout where the person states
/// a choice.
fn decided(checkout: &std::path::Path) -> Chat {
    Chat {
        project: Some(checkout.to_str().unwrap().into()),
        repository: Some(ORIGIN.into()),
        messages: vec![NormalizedMessage {
            source: None,
            id: "said".into(),
            ordinal: 0,
            context: MessageContext::Linear,
            role: Role::User,
            content: "Use stock PostgreSQL, and maybe tabs.".into(),
            dialogue_text: Some(String::new()),
            created_at: Some(1_762_128_000_000),
            attachments: vec![],
            tools: Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        }]
        .into(),
        ..chat(Some(""))
    }
}

fn save(fixture: &Fixture, operation: &str, record: &Value) {
    let mut arguments = json!({
        "operation_id": operation, "action": "create", "recorded_by": "user",
        "scope": {"kind": "repository", "identity": ORIGIN},
    });
    for (name, value) in record.as_object().unwrap() {
        arguments[name] = value.clone();
    }
    let saved = fixture.tool(fixture.path(), "record", &arguments);
    assert_ne!(saved["isError"], true, "{saved}");
}

fn git(directory: &std::path::Path, arguments: &[&str]) {
    let status = std::process::Command::new("git")
        .args(arguments)
        .current_dir(directory)
        .status()
        .unwrap();
    assert!(status.success(), "git {arguments:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[expect(
    clippy::too_many_lines,
    reason = "one checkout is followed from its first status through a moved repository and a worktree"
)]
async fn status_reports_the_projects_memory_index_and_follows_a_moved_repository() {
    let fixture = Fixture::new().await;
    let project = fixture.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    // As Git names it, whatever the temporary directory links through.
    let project = std::fs::canonicalize(project).unwrap();
    fixture.service.seed(&decided(&project)).await;
    save(
        &fixture,
        "decision",
        &json!({"kind": "decision", "state": "accepted", "review": "established",
            "statement": "Use stock PostgreSQL.",
            "evidence": [{"message_id": "said", "quote": "Use stock PostgreSQL",
                "purpose": "endorsement"}]}),
    );
    save(
        &fixture,
        "candidate",
        &json!({"kind": "preference", "state": "active", "review": "candidate",
            "statement": "Indent with tabs.",
            "evidence": [{"message_id": "said", "quote": "maybe tabs"}]}),
    );
    git(&project, &["init", "-q"]);
    git(&project, &["remote", "add", "origin", ORIGIN]);

    // The index an agent's session starts with, as recall returns it.
    let scope = json!({"kind": "repository", "identity": ORIGIN});
    let recalled = fixture.tool(
        &project,
        "recall_records",
        &json!({"scope": scope, "format": "index", "include_personal": true}),
    );
    let index = &recalled["structuredContent"]["index"];
    assert_eq!(index["lines"].as_array().unwrap().len(), 1, "{recalled}");
    let line = &index["lines"][0];
    assert_eq!(line["statement"], "Use stock PostgreSQL.");
    assert_eq!(line["kind"], "decision");
    assert_eq!(line["valid_from"], 1_762_128_000_000_i64);
    // Under its kind's heading, by the short key get_record takes.
    let id = line["id"].as_str().unwrap();
    let key = line["key"].as_str().unwrap();
    assert_eq!(key.len(), 12);
    assert!(id.rsplit('/').next().unwrap().starts_with(key), "{line}");
    let shown = format!("Decisions:\n- [{key}] \"Use stock PostgreSQL.\"\n");
    assert_eq!(index["bytes"], shown.len());
    let read = fixture.tool(&project, "get_record", &json!({"id": key}));
    assert_eq!(read["structuredContent"]["id"], id, "{read}");

    // Status counts the same index from anywhere inside the checkout.
    let output = fixture
        .command(&["status"])
        .current_dir(project.join("src"))
        .output()
        .unwrap();
    let status: Value = serde_json::from_slice(&output.stdout).unwrap();
    // The checkout's project, named after its repository until the person
    // names it.
    let named = status["memory"]["project"].clone();
    assert_eq!(
        named,
        json!({"key": "example.test/project", "name": "project"}),
        "{status}"
    );
    assert_eq!(
        status["memory"],
        json!({"scope": scope, "project": named, "records": 1, "needs_review": 1,
            "index_bytes": shown.len(), "index_budget": 4096, "index_omitted": 0}),
        "{status}"
    );
    assert!(status.get("memory_error").is_none());
    let told = fixture.tool(&project, "status", &json!({}));
    let text = told["content"][0]["text"].as_str().unwrap();
    let expected = format!(
        "Memory for project (repository {ORIGIN}): 1 in force · 1 to review · session index {} of 4096 bytes",
        shown.len()
    );
    assert!(text.contains(&expected), "{text}");
    assert_eq!(told["structuredContent"]["memory"], status["memory"]);

    // The repository moves to another owner. Its memory was saved under the
    // old address; the checkout's folder carries it to the new one, in
    // status, in the session index and from a worktree of the checkout.
    git(&project, &["remote", "set-url", "origin", MOVED]);
    let output = fixture
        .command(&["status"])
        .current_dir(&project)
        .output()
        .unwrap();
    let moved: Value = serde_json::from_slice(&output.stdout).unwrap();
    // The project is the repository where it is now; what was saved under
    // its earlier address is part of it.
    let named = json!({"key": "example.test/moved/project", "name": "project"});
    assert_eq!(moved["memory"]["project"], named, "{moved}");
    assert_eq!(moved["memory"]["records"], 1);
    assert_eq!(moved["memory"]["also"], json!(["example.test/project"]));
    assert_eq!(
        moved["memory"]["scope"],
        json!({"kind": "repository", "identity": MOVED})
    );
    let told = fixture.tool(&project, "status", &json!({}));
    let text = told["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains(&format!(
            "Memory for project (repository {MOVED}): 1 in force"
        )),
        "{text}"
    );
    assert!(
        text.contains("also saved under example.test/project"),
        "{text}"
    );
    git(
        &project,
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
    let linked = fixture.path().join("linked");
    git(
        &project,
        &[
            "worktree",
            "add",
            "-q",
            linked.to_str().unwrap(),
            "-b",
            "topic",
        ],
    );
    let recalled = fixture.tool(
        &linked,
        "recall_records",
        &json!({"scope": {"kind": "repository", "identity": MOVED}, "format": "index"}),
    );
    let answer = &recalled["structuredContent"];
    assert_eq!(
        answer["index"]["lines"][0]["statement"], "Use stock PostgreSQL.",
        "{recalled}"
    );
    assert_eq!(answer["project"], named);
    // Each record still says where it was saved.
    let listed = fixture.tool(
        &linked,
        "list_records",
        &json!({"scope": {"kind": "repository", "identity": MOVED}}),
    );
    let record = &listed["structuredContent"]["records"][0];
    assert_eq!(record["scope"], scope, "{listed}");
    assert_eq!(record["project"], named);

    // The projects tool lists the project with what it is also known by,
    // and moves a record only after a preview is confirmed.
    let listed = fixture.tool(&linked, "projects", &json!({}));
    let found = &listed["structuredContent"]["projects"][0];
    assert_eq!(found["key"], "example.test/moved/project", "{listed}");
    assert_eq!(
        found["aliases"][0]["identifier"],
        json!({"kind": "repository", "address": "example.test/project"})
    );
    assert_eq!(found["aliases"][0]["source"], "detected");
    let id = record["id"].as_str().unwrap();
    let ask = json!({"action": "move", "records": [id], "to": {"kind": "personal"}});
    let preview = fixture.tool(&linked, "projects", &ask);
    let previewed = &preview["structuredContent"];
    assert_eq!(previewed["moved"], false, "{preview}");
    assert_eq!(previewed["decisions"], 1);
    assert_eq!(previewed["records"][0]["scope"], scope);
    let mut confirm = ask.clone();
    confirm["confirm"] = json!("not the preview");
    assert_eq!(fixture.tool(&linked, "projects", &confirm)["isError"], true);
    confirm["confirm"] = previewed["revision"].clone();
    let moved_now = fixture.tool(&linked, "projects", &confirm);
    assert_eq!(moved_now["structuredContent"]["moved"], true, "{moved_now}");
    let read = fixture.tool(&linked, "get_record", &json!({"id": id, "history": true}));
    let read = &read["structuredContent"];
    assert_eq!(read["scope"], json!({"kind": "personal"}), "{read}");
    assert_eq!(read["revisions"][0]["moved_from"], scope);
    assert!(read.get("project").is_none());

    // Outside a checkout there is no project to report.
    let output = fixture
        .command(&["status"])
        .current_dir(fixture.path())
        .output()
        .unwrap();
    let status: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(status.get("memory").is_none(), "{status}");
    fixture.cleanup().await;
}
