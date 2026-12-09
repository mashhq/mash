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
