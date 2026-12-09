//! Message origins come from the records' own fields and change nothing else:
//! the same records without those fields keep their identities and text.
use super::*;
use crate::MessageOrigin;

fn parse(
    path: &Path,
    provider: Provider,
    lines: &[serde_json::Value],
) -> Vec<crate::NormalizedMessage> {
    let mut file = fs::File::create(path).unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
    let parsed = match provider {
        Provider::ClaudeCode => parse_claude(path),
        _ => parse_codex(path),
    };
    parsed.unwrap().chat.unwrap().messages.inline().to_vec()
}

/// The records as an agent that recorded no origin would have written them.
fn unmarked(lines: &[serde_json::Value]) -> Vec<serde_json::Value> {
    lines
        .iter()
        .cloned()
        .map(|mut line| {
            let record = line.as_object_mut().unwrap();
            for field in ["origin", "turnOrigin", "promptSource"] {
                record.remove(field);
            }
            if let Some(payload) = record
                .get_mut("payload")
                .and_then(serde_json::Value::as_object_mut)
            {
                payload.remove("internal_chat_message_metadata_passthrough");
            }
            line
        })
        .collect()
}

/// `expected` from the marked records, `unmarked_expected` from the same
/// records without their origin fields, at the same path.
fn check(
    provider: Provider,
    lines: &[serde_json::Value],
    expected: &[MessageOrigin],
    unmarked_expected: &[MessageOrigin],
) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("chat.jsonl");
    let marked = parse(&path, provider, lines);
    let origins = |messages: &[crate::NormalizedMessage]| {
        messages
            .iter()
            .map(|message| message.origin)
            .collect::<Vec<_>>()
    };
    assert_eq!(origins(&marked), expected, "{provider:?}");
    let plain = parse(&path, provider, &unmarked(lines));
    assert_eq!(origins(&plain), unmarked_expected, "{provider:?}");
    let shape = |messages: &[crate::NormalizedMessage]| {
        messages
            .iter()
            .map(|message| {
                (
                    message.id.clone(),
                    message.ordinal,
                    message.context.clone(),
                    message.role.clone(),
                    message.content.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(shape(&marked), shape(&plain), "{provider:?}");
}

#[test]
fn claude_code_origins_follow_its_origin_fields() {
    let user = |uuid: &str, parent: Option<&str>, extra: serde_json::Value, text: &str| {
        let mut record = serde_json::json!({
            "type":"user","sessionId":"chat","uuid":uuid,"parentUuid":parent,
            "timestamp":"2026-12-09T10:00:00Z","message":{"role":"user","content":text}
        });
        record
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        record
    };
    let lines = [
        user(
            "prompt",
            None,
            serde_json::json!({"origin":{"kind":"human"},"turnOrigin":"human"}),
            "summarise the build",
        ),
        serde_json::json!({
            "type":"assistant","sessionId":"chat","uuid":"answer","parentUuid":"prompt",
            "timestamp":"2026-12-09T10:00:01Z",
            "message":{"role":"assistant","content":[{"type":"text","text":"Working on it"}]}
        }),
        user(
            "stopped",
            Some("answer"),
            serde_json::json!({}),
            "[Request interrupted by user]",
        ),
        user(
            "notice",
            Some("stopped"),
            serde_json::json!({"origin":{"kind":"task-notification"},"turnOrigin":"task_notification"}),
            "<task-notification>build finished</task-notification> the build passed",
        ),
        user(
            "script",
            Some("notice"),
            serde_json::json!({"turnOrigin":"sdk","promptSource":"sdk"}),
            "/mash:recall the release plan",
        ),
    ];
    check(
        Provider::ClaudeCode,
        &lines,
        &[
            MessageOrigin::Person,
            MessageOrigin::Person,
            MessageOrigin::Harness,
            MessageOrigin::Notification,
            MessageOrigin::Program,
        ],
        // The interruption marker is recognised by its text alone.
        &[
            MessageOrigin::Person,
            MessageOrigin::Person,
            MessageOrigin::Harness,
            MessageOrigin::Person,
            MessageOrigin::Person,
        ],
    );
}

#[test]
fn codex_origins_follow_its_content_item_kinds() {
    let message = |id: &str, role: &str, kinds: &[&str], text: &str| {
        serde_json::json!({"type":"response_item","timestamp":"2026-12-09T10:00:00Z","payload":{
            "type":"message","id":id,"role":role,"content":[{"type":"input_text","text":text}],
            "internal_chat_message_metadata_passthrough":{"turn_id":"turn","content_item_kinds":kinds}
        }})
    };
    let lines = [
        message(
            "page",
            "user",
            &["additional_content.codex_apps_open_page"],
            "<external_codex_apps_open_page>{\"page_id\":null}</external_codex_apps_open_page>",
        ),
        message("request", "user", &["user.text"], "tidy the parser"),
        message("answer", "assistant", &["goal.internal_context"], "Tidied"),
    ];
    check(
        Provider::Codex,
        &lines,
        &[
            MessageOrigin::Harness,
            MessageOrigin::Person,
            MessageOrigin::Person,
        ],
        &[MessageOrigin::Person; 3],
    );
}

#[test]
fn claude_code_subagent_prompts_come_from_the_parent_agent() {
    let user = |uuid: &str, parent: Option<&str>, extra: serde_json::Value, text: &str| {
        let mut record = serde_json::json!({
            "type":"user","sessionId":"parent","agentId":"worker","isSidechain":true,
            "uuid":uuid,"parentUuid":parent,"timestamp":"2026-12-09T10:00:00Z",
            "message":{"role":"user","content":text}
        });
        record
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        record
    };
    let lines = [
        user(
            "task",
            None,
            serde_json::json!({}),
            "Review the parser change",
        ),
        user(
            "reminder",
            Some("task"),
            serde_json::json!({"isMeta":true}),
            "Your final report must name every file",
        ),
        user(
            "coordinator",
            Some("reminder"),
            serde_json::json!({"isMeta":true,"origin":{"kind":"coordinator"}}),
            "The coordinator sent a message",
        ),
        user(
            "notice",
            Some("coordinator"),
            serde_json::json!({"origin":{"kind":"task-notification"}}),
            "<task-notification>tests passed</task-notification> tests passed",
        ),
        user(
            "stopped",
            Some("notice"),
            serde_json::json!({}),
            "[Request interrupted by user]",
        ),
        user(
            "typed",
            Some("stopped"),
            serde_json::json!({"origin":{"kind":"human"}}),
            "also check the docs",
        ),
        user(
            "results",
            Some("typed"),
            serde_json::json!({}),
            "<system-reminder>context only</system-reminder>",
        ),
    ];
    check(
        Provider::ClaudeCode,
        &lines,
        &[
            MessageOrigin::Agent,
            MessageOrigin::Harness,
            MessageOrigin::Agent,
            MessageOrigin::Notification,
            MessageOrigin::Harness,
            MessageOrigin::Person,
            // No dialogue: nobody's prompt.
            MessageOrigin::Person,
        ],
        // Without origin fields every sidechain prompt is the parent's.
        &[
            MessageOrigin::Agent,
            MessageOrigin::Harness,
            MessageOrigin::Harness,
            MessageOrigin::Agent,
            MessageOrigin::Harness,
            MessageOrigin::Agent,
            MessageOrigin::Person,
        ],
    );
}

#[test]
fn codex_subagent_rollouts_take_their_prompts_from_the_parent_agent() {
    let meta = |id: &str, source: serde_json::Value| {
        serde_json::json!({"type":"session_meta","payload":{
            "id":id,"session_id":"parent","cwd":"/repo","source":source}})
    };
    let message = |id: &str, role: &str, kinds: &[&str], text: &str| {
        serde_json::json!({"type":"response_item","timestamp":"2026-12-09T10:00:00Z","payload":{
            "type":"message","id":id,"role":role,"content":[{"type":"input_text","text":text}],
            "internal_chat_message_metadata_passthrough":{"content_item_kinds":kinds}
        }})
    };
    let spawned =
        serde_json::json!({"subagent":{"thread_spawn":{"parent_thread_id":"parent","depth":1}}});
    let lines = [
        meta("child", spawned),
        message(
            "context",
            "user",
            &["environments.environment_context"],
            "<environment_context>cwd</environment_context> repo",
        ),
        message("task", "user", &["user.text"], "Update the README"),
        message("answer", "assistant", &[], "Updated"),
    ];
    check(
        Provider::Codex,
        &lines,
        &[
            MessageOrigin::Harness,
            MessageOrigin::Agent,
            MessageOrigin::Person,
        ],
        &[
            MessageOrigin::Agent,
            MessageOrigin::Agent,
            MessageOrigin::Person,
        ],
    );
    // The same messages in a rollout the person started stay theirs.
    let mut own = lines.clone();
    own[0] = meta("child", serde_json::json!("vscode"));
    check(
        Provider::Codex,
        &own,
        &[
            MessageOrigin::Harness,
            MessageOrigin::Person,
            MessageOrigin::Person,
        ],
        &[MessageOrigin::Person; 3],
    );
}
