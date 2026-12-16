use super::*;
use crate::tools::{Activity, DurationSource, Execution, ExecutionStatus};
use serde_json::json;

#[test]
fn opencode_legacy_parts_split_the_same_way_keyed_by_their_rows() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    upstream.execute_batch("INSERT INTO message VALUES('step','beta',1790726400001,'{\"role\":\"assistant\"}');
        INSERT INTO part VALUES('prt_1','step','beta','{\"type\":\"step-start\"}');
        INSERT INTO part VALUES('prt_2','step','beta','{\"type\":\"reasoning\",\"text\":\"legacy thought\",\"time\":{\"start\":1}}');
        INSERT INTO part VALUES('prt_3','step','beta','{\"type\":\"text\",\"text\":\"Legacy answer\"}');
        INSERT INTO part VALUES('prt_4','step','beta','{\"type\":\"tool\",\"callID\":\"toolu_1\",\"tool\":\"read\",\"state\":{\"status\":\"completed\",\"input\":{\"filePath\":\"/work/importer.py\"},\"output\":\"legacy output\",\"title\":\"importer.py\",\"metadata\":{},\"time\":{\"start\":1,\"end\":2}}}');
        INSERT INTO part VALUES('prt_5','step','beta','{\"type\":\"tool\",\"callID\":\"toolu_2\",\"tool\":\"bash\",\"state\":{\"status\":\"error\",\"input\":{\"command\":\"false\"},\"error\":\"legacy failure\",\"time\":{\"start\":1,\"end\":2}}}');
        INSERT INTO part VALUES('prt_6','step','beta','{\"type\":\"tool\",\"callID\":\"toolu_3\",\"tool\":\"grep\",\"state\":{\"status\":\"pending\",\"input\":{},\"raw\":\"\"}}');
        INSERT INTO part VALUES('prt_7','step','beta','{\"type\":\"step-finish\",\"reason\":\"tool-calls\"}');").unwrap();
    let source = discover(&path).unwrap().remove(1).identity;
    let chat = parse(&source).unwrap().chat.unwrap();
    let completed = Execution {
        status: Some(ExecutionStatus::Completed),
        duration_ms: Some(1),
        started_at_ms: Some(1),
        completed_at_ms: Some(2),
        duration_source: Some(DurationSource::ExecutionBoundaries),
    };
    let failed = Execution {
        status: Some(ExecutionStatus::Error),
        ..completed.clone()
    };
    assert_eq!(
        shape(&chat)[1..],
        [
            aside(Role::Assistant, "[Thinking] legacy thought"),
            reply("Legacy answer"),
            call(
                "read",
                "toolu_1",
                &json!({"filePath":"/work/importer.py"}),
                Some(completed)
            ),
            result("toolu_1", "legacy output", false),
            call("bash", "toolu_2", &json!({"command":"false"}), Some(failed)),
            result("toolu_2", "legacy failure", true),
            call("grep", "toolu_3", &json!({}), None),
        ]
    );
    let rows = chat.messages.inline();
    for (row, suffix) in [
        (1, Some("reasoning:prt_2")),
        (2, None),
        (3, Some("tool:prt_4")),
        (4, Some("result:prt_4")),
    ] {
        let mut parts = vec!["step"];
        parts.extend(suffix);
        assert_eq!(rows[row].id, message_id(&source, &parts), "{suffix:?}");
    }
    assert_ordered_and_distinct(&chat);
}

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
}
