//! Messages the person sent while Claude Code was working, in the shapes
//! Claude Code 2.1.2xx–2.1.33x writes them (text invented): delivered inside
//! the turn as a `queued_command` attachment, taken at the turn's end as an
//! ordinary prompt, or taken back before delivery.
use super::*;
use crate::MessageOrigin;
use crate::message_context::MessageContext;
use crate::turns::Boundary::{Start, UserReply};
use serde_json::{Value, json};

const SESSION: &str = "queued-session";

fn at(second: u32) -> String {
    format!("2026-12-15T10:00:{second:02}Z")
}

pub(crate) fn prompt(uuid: &str, parent: Option<&str>, second: u32, text: &str) -> Value {
    json!({"type":"user","sessionId":SESSION,"uuid":uuid,"parentUuid":parent,
        "timestamp":at(second),"origin":{"kind":"human"},"turnOrigin":"human",
        "message":{"role":"user","content":text}})
}

pub(crate) fn tool_call(uuid: &str, parent: &str, second: u32, call: &str) -> Value {
    json!({"type":"assistant","sessionId":SESSION,"uuid":uuid,"parentUuid":parent,
        "timestamp":at(second),"message":{"role":"assistant","model":"model-a","content":[
            {"type":"tool_use","id":call,"name":"Bash","input":{"command":"cargo test"}}]}})
}

pub(crate) fn tool_result(uuid: &str, parent: &str, second: u32, call: &str) -> Value {
    json!({"type":"user","sessionId":SESSION,"uuid":uuid,"parentUuid":parent,
        "timestamp":at(second),"message":{"role":"user","content":[
            {"type":"tool_result","tool_use_id":call,"content":"test result: ok"}]}})
}

pub(crate) fn answer(uuid: &str, parent: &str, second: u32, text: &str) -> Value {
    json!({"type":"assistant","sessionId":SESSION,"uuid":uuid,"parentUuid":parent,
        "timestamp":at(second),"message":{"role":"assistant","model":"model-a",
            "content":[{"type":"text","text":text}]}})
}

pub(crate) fn enqueue(second: u32, text: &str) -> Value {
    json!({"type":"queue-operation","operation":"enqueue","timestamp":at(second),
        "sessionId":SESSION,"content":text})
}

pub(crate) fn dequeue(second: u32) -> Value {
    json!({"type":"queue-operation","operation":"dequeue","timestamp":at(second),"sessionId":SESSION})
}

pub(crate) fn removed(second: u32, text: &str, reason: Option<&str>, command: &str) -> Value {
    let mut record = json!({"type":"queue-operation","operation":"remove","timestamp":at(second),
        "sessionId":SESSION,"content":text,"commandUuid":command,"deliveryId":format!("d-{command}")});
    if let Some(reason) = reason {
        record["reason"] = reason.into();
    }
    record
}

/// A `queued_command` attachment as Claude Code writes one it delivered
/// inside the turn, with its own rendering of the text.
pub(crate) fn delivered(
    uuid: &str,
    parent: &str,
    second: u32,
    command: &str,
    prompt: &Value,
) -> Value {
    let text = prompt.as_str().unwrap_or("[image]").to_owned();
    json!({"type":"attachment","sessionId":SESSION,"uuid":uuid,"parentUuid":parent,
        "isSidechain":false,"timestamp":at(second),"cwd":"/work/app","gitBranch":"main",
        "userType":"external","entrypoint":"cli","version":"2.1.320",
        "rendered":[{"content":format!(
            "<system-reminder>\nThe user sent a new message while you were working:\n{text}\n</system-reminder>")}],
        "attachment":{"type":"queued_command","prompt":prompt,"commandMode":"prompt",
            "origin":{"kind":"human"},"humanTurn":true,"source_uuid":command,
            "delivery_id":format!("d-{command}"),"timestamp":at(second)}})
}

fn write(lines: &[Value]) -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("chat.jsonl");
    let mut file = fs::File::create(&path).unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
    (directory, path)
}

fn messages(lines: &[Value]) -> Vec<crate::NormalizedMessage> {
    let (_directory, path) = write(lines);
    let chat = parse_claude(&path).unwrap().chat.unwrap();
    assert_eq!(chat.id, SESSION);
    chat.messages.inline().to_vec()
}

fn id(uuid: &str) -> String {
    stable_id("claude-message", &[SESSION, uuid])
}

fn dialogue(message: &crate::NormalizedMessage) -> &str {
    message.dialogue_text.as_deref().unwrap_or(&message.content)
}

/// A mid-turn message, then two more sent together, each where it reached
/// the agent, around the queue operations Claude Code writes beside them.
pub(crate) fn mid_turn() -> Vec<Value> {
    vec![
        prompt("p1", None, 0, "run the tests"),
        tool_call("a1", "p1", 1, "c1"),
        enqueue(2, "and the linter too"),
        tool_result("r1", "a1", 3, "c1"),
        delivered("q1", "r1", 4, "cmd-1", &json!("and the linter too")),
        removed(4, "and the linter too", Some("absorbed_mid_turn"), "cmd-1"),
        tool_call("a2", "q1", 5, "c2"),
        enqueue(6, "skip the slow ones"),
        enqueue(6, "then summarise"),
        tool_result("r2", "a2", 7, "c2"),
        delivered("q2", "r2", 8, "cmd-2", &json!("skip the slow ones")),
        removed(8, "skip the slow ones", Some("absorbed_mid_turn"), "cmd-2"),
        delivered("q3", "q2", 8, "cmd-3", &json!("then summarise")),
        removed(8, "then summarise", Some("absorbed_mid_turn"), "cmd-3"),
        answer(
            "a3",
            "q3",
            9,
            "Tests and linter pass; skipped the slow ones.",
        ),
    ]
}

#[test]
fn messages_sent_mid_turn_are_the_persons_where_they_were_delivered() {
    let messages = messages(&mid_turn());
    let shape = messages
        .iter()
        .map(|message| {
            (
                message.id.clone(),
                message.role.as_str().to_owned(),
                dialogue(message).to_owned(),
                message.origin,
            )
        })
        .collect::<Vec<_>>();
    let user = |uuid: &str, text: &str| {
        (
            id(uuid),
            "user".to_owned(),
            text.to_owned(),
            MessageOrigin::Person,
        )
    };
    let agent = |uuid: &str, text: &str| {
        (
            id(uuid),
            "assistant".to_owned(),
            text.to_owned(),
            MessageOrigin::Person,
        )
    };
    assert_eq!(
        shape,
        [
            user("p1", "run the tests"),
            agent("a1", ""),
            user("r1", ""),
            user("q1", "and the linter too"),
            agent("a2", ""),
            user("r2", ""),
            user("q2", "skip the slow ones"),
            user("q3", "then summarise"),
            agent("a3", "Tests and linter pass; skipped the slow ones."),
        ]
    );
    // Branch ancestry runs through each message as Claude Code recorded it.
    let parents = messages
        .iter()
        .map(|message| match &message.context {
            MessageContext::Parent { id } => Some(id.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    let parent = |uuid: &str| Some(id(uuid));
    assert_eq!(
        parents,
        [
            None,
            parent("p1"),
            parent("a1"),
            parent("r1"),
            parent("q1"),
            parent("a2"),
            parent("r2"),
            parent("q2"),
            parent("q3"),
        ]
    );
    let queued = &messages[3];
    assert_eq!(queued.created_at, Some(1_797_328_804_000));
    assert_eq!(queued.content, "and the linter too");
    assert!(queued.tools.tool_calls.is_empty() && queued.tools.tool_results.is_empty());
}

#[test]
fn a_message_taken_back_or_taken_at_the_turns_end_is_read_once() {
    let lines = [
        prompt("p1", None, 0, "run the tests"),
        tool_call("a1", "p1", 1, "c1"),
        // Taken back for editing, then cleared: never delivered.
        enqueue(2, "draft that was withdrawn"),
        dequeue(3),
        enqueue(3, "second draft, also withdrawn"),
        removed(4, "second draft, also withdrawn", None, "cmd-x"),
        enqueue(4, "cancelled with the turn"),
        removed(
            4,
            "cancelled with the turn",
            Some("cleared_on_cancel"),
            "cmd-y",
        ),
        tool_result("r1", "a1", 5, "c1"),
        answer("a2", "r1", 6, "All green."),
        // Sent while working and taken when the turn ended: an ordinary prompt.
        enqueue(6, "now open a pull request"),
        dequeue(7),
        prompt("p2", Some("a2"), 7, "now open a pull request"),
        answer("a3", "p2", 8, "Opened."),
    ];
    let messages = messages(&lines);
    let texts = messages.iter().map(dialogue).collect::<Vec<_>>();
    assert_eq!(
        texts,
        [
            "run the tests",
            "",
            "",
            "All green.",
            "now open a pull request",
            "Opened."
        ]
    );
}

#[test]
fn only_the_persons_queued_commands_become_messages() {
    let other = |uuid: &str, parent: &str, attachment: Value| {
        json!({"type":"attachment","sessionId":SESSION,"uuid":uuid,"parentUuid":parent,
            "timestamp":at(4),"attachment":attachment})
    };
    let lines = [
        prompt("p1", None, 0, "run the tests"),
        tool_call("a1", "p1", 1, "c1"),
        tool_result("r1", "a1", 3, "c1"),
        other(
            "n1",
            "r1",
            json!({"type":"queued_command","commandMode":"task-notification",
            "prompt":"<task-notification>build finished</task-notification>",
            "origin":{"kind":"task-notification","producer":"session-task"}}),
        ),
        other(
            "n2",
            "n1",
            json!({"type":"queued_command","commandMode":"prompt","isMeta":true,
            "prompt":"<cross-session-message>status?</cross-session-message>",
            "origin":{"kind":"peer","from":"uds:/run/x"}}),
        ),
        other(
            "n3",
            "n2",
            json!({"type":"queued_command","prompt":"<agent-message>done</agent-message>",
            "origin":{"kind":"coordinator"}}),
        ),
        other(
            "n4",
            "n3",
            json!({"type":"file","filename":"notes.md","content":"file text"}),
        ),
        delivered(
            "q1",
            "n4",
            5,
            "cmd-1",
            &json!([
            {"type":"image","source":{"type":"base64","media_type":"image/png","data":"iVBORw0KGgo="}},
            {"type":"text","text":"this is what I see"}]),
        ),
        answer("a2", "q1", 6, "That dialog is from the installer."),
    ];
    let messages = messages(&lines);
    let texts = messages.iter().map(dialogue).collect::<Vec<_>>();
    assert_eq!(
        texts,
        [
            "run the tests",
            "",
            "",
            "this is what I see",
            "That dialog is from the installer."
        ]
    );
    // The skipped attachments stay links in the ancestry, as before.
    assert_eq!(messages[3].context, MessageContext::Parent { id: id("r1") });
    assert_eq!(
        messages[3].content,
        "[Attachment: image]\nthis is what I see"
    );
    assert_eq!(messages[3].attachments.len(), 1);
}

#[test]
fn a_mid_turn_message_starts_the_turn_its_answers_belong_to() {
    let messages = messages(&mid_turn());
    let ordinals = messages
        .iter()
        .map(|message| (message.id.as_str(), message.ordinal))
        .collect::<std::collections::HashMap<_, _>>();
    let roles = messages
        .iter()
        .map(|message| message.role.clone())
        .collect::<Vec<_>>();
    let sources = messages
        .iter()
        .zip(&roles)
        .map(|(message, role)| crate::turns::Source {
            id: &message.id,
            ordinal: message.ordinal,
            role,
            projection: dialogue(message),
            context_parent: match &message.context {
                MessageContext::Parent { id } => Some(ordinals[id.as_str()]),
                _ => None,
            },
        })
        .collect::<Vec<_>>();
    let turns = crate::turns::extract(SESSION, &sources);
    let members = turns
        .iter()
        .map(|turn| (turn.prompts.clone(), turn.answers.clone(), turn.boundary))
        .collect::<Vec<_>>();
    // A turn is its prompts, then their answers. The agent's work after a
    // mid-turn message answers it, so the message opens the next turn, and
    // messages sent together open one. Tool steps have no dialogue and are
    // in no turn.
    assert_eq!(
        members,
        [
            (vec![0], vec![], Start),
            (vec![3], vec![], UserReply),
            (vec![6, 7], vec![8], UserReply),
        ]
    );
}

/// A source that grew by any number of records reads as what it read before
/// and more after it, so a delta carries only the messages after its base.
#[test]
fn a_grown_source_keeps_what_it_read_before_as_its_prefix() {
    let lines = mid_turn();
    let whole = messages(&lines)
        .iter()
        .map(|message| serde_json::to_value(message).unwrap())
        .collect::<Vec<_>>();
    for cut in 1..lines.len() {
        let earlier = messages(&lines[..cut])
            .iter()
            .map(|message| serde_json::to_value(message).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(earlier, whole[..earlier.len()], "cut after {cut} records");
    }
}
