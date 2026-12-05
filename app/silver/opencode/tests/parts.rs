//! How synthetic messages, reasoning and tool parts become stored messages.
use super::*;
use crate::{
    role::Role,
    tools::{Activity, Execution, ExecutionStatus},
};
use serde_json::json;

#[test]
fn opencode_synthetic_messages_are_context_and_never_prompts() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    upstream.execute_batch("INSERT INTO session_message VALUES('synthetic','alpha','synthetic',3,1790726402000,'{\"text\":\"injectedcontinuation\",\"description\":\"Continue\"}');
        INSERT INTO part VALUES('part2','legacy','beta','{\"type\":\"text\",\"text\":\"injectedwrapper\",\"synthetic\":true}');
        INSERT INTO part VALUES('part3','legacy','beta','{\"type\":\"text\",\"text\":\"ignoredwrapper\",\"ignored\":true}');
        INSERT INTO message VALUES('wrapper','beta',1790726400001,'{\"role\":\"user\"}');
        INSERT INTO part VALUES('part4','wrapper','beta','{\"type\":\"text\",\"text\":\"onlyinjected\",\"synthetic\":true}');").unwrap();
    let sources = discover(&path).unwrap();

    let current = parse(&sources[0].identity).unwrap().chat.unwrap();
    let rows = current.messages.inline();
    let injected = rows.last().unwrap();
    assert_eq!(injected.role, Role::System);
    assert_eq!(injected.content, "injectedcontinuation");
    assert_eq!(injected.dialogue_text.as_deref(), Some(""));
    assert_eq!(
        injected.id,
        message_id(&sources[0].identity, &["synthetic"])
    );
    assert!(
        rows.iter()
            .filter(|m| m.role == Role::User)
            .all(|m| m.content == "Fix the cBioPortal importer")
    );

    // A legacy prompt keeps what was typed; what OpenCode added sits beside it.
    let legacy = parse(&sources[1].identity).unwrap().chat.unwrap();
    assert_eq!(
        shape(&legacy),
        [
            (
                Role::User,
                "independent native history".to_owned(),
                Some("independent native history".to_owned()),
                Activity::default()
            ),
            aside(Role::System, "injectedwrapper\nignoredwrapper"),
            aside(Role::System, "onlyinjected"),
        ]
    );
    assert_eq!(
        legacy.messages.inline()[0].id,
        message_id(&sources[1].identity, &["legacy"])
    );
    assert_ordered_and_distinct(&legacy);

    let mut writer = Storage::open_writer(&directory.path().join("index.sqlite3")).unwrap();
    index(&mut writer, &options(&path)).unwrap();
    writer.commit_writer().unwrap();
    for text in ["injectedcontinuation", "injectedwrapper", "onlyinjected"] {
        assert!(
            crate::storage::test_support::projections_with_text(&writer, text, None).is_empty()
        );
    }
}

#[test]
fn opencode_reasoning_and_tools_are_their_own_messages_beside_the_reply() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    upstream
        .execute(
            "UPDATE session_message SET data=?1 WHERE id='assistant'",
            [current_step().to_string()],
        )
        .unwrap();
    let source = discover(&path).unwrap().remove(0).identity;
    let chat = parse(&source).unwrap().chat.unwrap();
    assert_eq!(
        shape(&chat)[1..],
        [
            aside(Role::Assistant, "[Thinking] weighing the parser"),
            reply("I will read the importer."),
            call(
                "read",
                "call_read",
                &json!({"filePath":"/work/importer.py"}),
                Some(Execution {
                    status: Some(ExecutionStatus::Completed),
                    ..Execution::default()
                })
            ),
            result(
                "call_read",
                "def parse(): ...\nFile plot.png: file:///work/plot.png",
                false
            ),
            call(
                "bash",
                "call_bash",
                &json!({"command":"false"}),
                Some(Execution {
                    status: Some(ExecutionStatus::Error),
                    ..Execution::default()
                })
            ),
            result("call_bash", "exit status 1", true),
            // A call still running, and one whose arguments are still arriving.
            call("grep", "call_slow", &json!({"pattern":"mutation"}), None),
            call("write", "call_partial", &json!("{\"filePath\":"), None),
            reply("The parser now validates input."),
        ]
    );
    let rows = chat.messages.inline();
    // The first passage of the reply is the message stored before the split.
    for (row, suffix) in [
        (1, Some("reasoning:0")),
        (2, None),
        (3, Some("tool:2")),
        (4, Some("result:2")),
        (9, Some("text:8")),
    ] {
        let mut parts = vec!["assistant"];
        parts.extend(suffix);
        assert_eq!(rows[row].id, message_id(&source, &parts), "{suffix:?}");
    }
    assert_ordered_and_distinct(&chat);
    assert!(rows.iter().all(|m| !m.content.contains("futurepartmarker")));

    // Only the replies are searchable, and reading again changes nothing.
    let local = directory.path().join("index.sqlite3");
    let mut writer = Storage::open_writer(&local).unwrap();
    index(&mut writer, &options(&path)).unwrap();
    writer.commit_writer().unwrap();
    for text in ["weighing", "def parse", "exit status"] {
        assert!(
            crate::storage::test_support::projections_with_text(&writer, text, None).is_empty()
        );
    }
    assert!(
        !crate::storage::test_support::projections_with_text(&writer, "validates input", None)
            .is_empty()
    );
    drop(writer);
    let mut writer = Storage::open_writer(&local).unwrap();
    let again = index(&mut writer, &options(&path)).unwrap();
    assert_eq!(again.checkpoint_skipped_sources, 2);
}
