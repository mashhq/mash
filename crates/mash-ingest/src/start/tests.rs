//! Starts read from made-up sessions shaped like the agents' own records.
use super::{ClaudeEntrypoint, CodexStart};
use crate::parsers::{parse_claude, parse_codex};
use mash_model::chat_start::{ChatStart, StartMode};
use serde_json::{Value, json};
use std::io::Write;

fn parsed(provider: crate::provider::Provider, lines: &[Value]) -> crate::Chat {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("chat.jsonl");
    let mut file = std::fs::File::create(&path).unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
    let parsed = match provider {
        crate::provider::Provider::ClaudeCode => parse_claude(&path),
        _ => parse_codex(&path),
    };
    parsed.unwrap().chat.unwrap()
}

fn start(mode: StartMode, via: &str) -> ChatStart {
    ChatStart::new(mode, Some(via))
}

fn codex(source: &Value) -> ChatStart {
    let lines = [
        json!({"type":"session_meta","timestamp":"2026-11-27T10:23:24Z","payload":{
            "id":"01a21c51-0000-7000-8000-000000000001","originator":"codex_exec",
            "cwd":"/work/demo","source":source}}),
        json!({"type":"response_item","timestamp":"2026-11-27T10:23:25Z","payload":{
            "type":"message","role":"user",
            "content":[{"type":"input_text","text":"Answer one question about the parser"}]}}),
        json!({"type":"response_item","timestamp":"2026-11-27T10:23:30Z","payload":{
            "type":"message","role":"assistant",
            "content":[{"type":"output_text","text":"It reads one record a line."}]}}),
    ];
    parsed(crate::provider::Provider::Codex, &lines)
        .origin
        .started
}

#[test]
fn codex_rollouts_start_as_their_session_meta_source_says() {
    assert_eq!(codex(&json!("exec")), start(StartMode::Headless, "exec"));
    assert_eq!(codex(&json!("cli")), start(StartMode::Interactive, "cli"));
    assert_eq!(
        codex(&json!("vscode")),
        start(StartMode::Interactive, "vscode")
    );
    assert_eq!(codex(&json!("mcp")), start(StartMode::Headless, "mcp"));
    // A name this build does not know keeps its text and an unknown mode.
    assert_eq!(
        codex(&json!("watch-tower")),
        start(StartMode::Unknown, "watch-tower")
    );
    // A spawned thread is a subagent, which its parent started.
    assert_eq!(
        codex(&json!({"subagent":{"other":"guardian"}})),
        start(StartMode::Headless, "subagent")
    );
    // No source, or one of another shape, records nothing.
    assert_eq!(codex(&Value::Null), ChatStart::default());
    assert_eq!(codex(&json!(["exec"])), ChatStart::default());
}

#[test]
fn codex_thread_store_sources_start_the_same_way() {
    let origin = crate::subagent::codex_origin("thread", "exec");
    assert_eq!(origin.started, start(StartMode::Headless, "exec"));
    assert!(origin.subagent.is_none());
    let spawned = crate::subagent::codex_origin(
        "thread",
        r#"{"subagent":{"thread_spawn":{"parent_thread_id":"parent"}}}"#,
    );
    assert_eq!(spawned.started, start(StartMode::Headless, "subagent"));
    assert!(spawned.subagent.is_some());
    assert_eq!(
        crate::subagent::codex_origin("thread", "").started,
        ChatStart::default()
    );
}

fn claude(entrypoint: Option<&str>, prompt: &Value) -> ChatStart {
    let mut first = json!({
        "type":"user","sessionId":"chat","uuid":"prompt","parentUuid":null,
        "timestamp":"2026-12-02T14:01:39Z","message":{"role":"user","content":"look at the parser"}
    });
    let record = first.as_object_mut().unwrap();
    record.extend(prompt.as_object().unwrap().clone());
    if let Some(entrypoint) = entrypoint {
        record.insert("entrypoint".into(), json!(entrypoint));
    }
    let lines = [
        json!({"type":"queue-operation","operation":"enqueue","sessionId":"chat"}),
        // Claude Code's own text before the prompt never decides the start.
        json!({
            "type":"user","sessionId":"chat","uuid":"skill","parentUuid":null,"isMeta":true,
            "turnOrigin":"sdk","entrypoint":entrypoint,
            "timestamp":"2026-12-02T14:01:38Z","message":{"role":"user","content":"skill text"}
        }),
        first,
        json!({
            "type":"assistant","sessionId":"chat","uuid":"answer","parentUuid":"prompt",
            "timestamp":"2026-12-02T14:01:45Z",
            "message":{"role":"assistant","content":[{"type":"text","text":"It reads lines."}]}
        }),
        json!({
            "type":"user","sessionId":"chat","uuid":"later","parentUuid":"answer",
            "turnOrigin":"human","origin":{"kind":"human"},
            "timestamp":"2026-12-02T14:02:00Z","message":{"role":"user","content":"thanks"}
        }),
    ];
    parsed(crate::provider::Provider::ClaudeCode, &lines)
        .origin
        .started
}

#[test]
fn claude_code_starts_follow_the_first_prompt_and_then_the_entrypoint() {
    let person = json!({"origin":{"kind":"human"},"turnOrigin":"human","promptSource":"sdk"});
    let program = json!({"turnOrigin":"sdk","promptSource":"sdk"});
    let silent = json!({});
    // The phone and desktop apps run Claude Code through the SDK too.
    assert_eq!(
        claude(Some("sdk-cli"), &person),
        start(StartMode::Interactive, "sdk-cli")
    );
    assert_eq!(
        claude(Some("sdk-cli"), &program),
        start(StartMode::Headless, "sdk-cli")
    );
    assert_eq!(
        claude(Some("sdk-cli"), &silent),
        start(StartMode::Unknown, "sdk-cli")
    );
    // A program can open a chat in the desktop app's own front end.
    assert_eq!(
        claude(Some("claude-desktop"), &program),
        start(StartMode::Headless, "claude-desktop")
    );
    assert_eq!(
        claude(Some("claude-desktop"), &silent),
        start(StartMode::Interactive, "claude-desktop")
    );
    assert_eq!(
        claude(Some("cli"), &json!({"turnOrigin":"host_synthetic"})),
        start(StartMode::Interactive, "cli")
    );
    assert_eq!(
        claude(Some("cli"), &json!({"turnOrigin":"scheduled"})),
        start(StartMode::Headless, "cli")
    );
    assert_eq!(
        claude(Some("jetbrains-plugin"), &silent),
        start(StartMode::Unknown, "jetbrains-plugin")
    );
    // Without an entrypoint the session records no start at all.
    assert_eq!(claude(None, &program), ChatStart::default());
}

#[test]
fn claude_code_subagent_transcripts_start_headless() {
    let line = |uuid: &str, parent: Option<&str>, kind: &str, content: Value| {
        json!({
            "type":kind,"sessionId":"parent-session","agentId":"a1","isSidechain":true,
            "entrypoint":"cli","uuid":uuid,"parentUuid":parent,
            "timestamp":"2026-12-02T14:01:39Z","message":{"role":kind,"content":content}
        })
    };
    let lines = [
        line("p", None, "user", json!("Find the parser's entry point")),
        line(
            "a",
            Some("p"),
            "assistant",
            json!([{"type":"text","text":"Found it"}]),
        ),
    ];
    let chat = parsed(crate::provider::Provider::ClaudeCode, &lines);
    assert!(chat.origin.subagent.is_some());
    assert_eq!(chat.origin.started, start(StartMode::Headless, "cli"));
}

#[test]
fn provider_names_round_trip() {
    for name in ["cli", "vscode", "exec", "mcp", "subagent", "other"] {
        assert_eq!(CodexStart::parse(name).name(), name);
    }
    for name in ["cli", "claude-desktop", "claude-vscode", "sdk-ts", "remote"] {
        assert_eq!(ClaudeEntrypoint::parse(name).name(), name);
    }
    assert_eq!(
        ClaudeEntrypoint::parse("sdk-py"),
        ClaudeEntrypoint::Sdk("sdk-py".into())
    );
}
