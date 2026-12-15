//! A read resumed after any complete record gives what reading the whole file
//! gives, and a resume the file no longer supports is not used.
use crate::provider::Provider;
use crate::{ParsedFile, resume};
use proptest::prelude::*;
use std::io::Write;
use std::path::Path;

mod cache_tests;

/// Everything a parse says, in one comparable value.
pub(crate) fn described(parsed: &ParsedFile) -> serde_json::Value {
    let chat = parsed.chat.as_ref().map(|chat| {
        let messages = chat
            .messages
            .rows()
            .unwrap()
            .map(|message| serde_json::to_value(message.unwrap().as_ref()).unwrap())
            .collect::<Vec<_>>();
        serde_json::json!({
            "id": chat.id,
            "provider": chat.provider,
            "source": format!("{:?}", chat.source),
            "lineage": chat.claude_lineage,
            "origin": format!("{:?}", chat.origin),
            "title_origin": chat.title_origin,
            "timestamp_origins": chat.timestamp_origins,
            "project": chat.project,
            "repository": chat.repository,
            "title": chat.title,
            "created_at": chat.created_at,
            "updated_at": chat.updated_at,
            "messages": messages,
        })
    });
    serde_json::json!({
        "chat": chat,
        "malformed": parsed.malformed_records,
        "issue": parsed.first_record_issue,
    })
}

/// A parse, or the error that ended it.
fn outcome(parsed: Result<ParsedFile, crate::AppError>) -> serde_json::Value {
    match parsed {
        Ok(parsed) => described(&parsed),
        Err(error) => serde_json::json!({"error": error.error.message}),
    }
}

fn whole(path: &Path, provider: Provider) -> serde_json::Value {
    outcome(match provider {
        Provider::ClaudeCode => crate::parsers::parse_claude(path),
        Provider::Codex => crate::parsers::parse_codex(path),
        _ => unreachable!(),
    })
}

fn cache(directory: &Path) -> resume::Kept {
    resume::Kept {
        manifest: directory.join("manifest.json"),
        log: directory.join("messages.jsonl"),
    }
}

/// Write `first` and read it, then append `then` and read again from where
/// the first read stopped; the second read must equal a whole read.
fn check(provider: Provider, first: &str, then: &str) -> bool {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.jsonl");
    std::fs::write(&path, first).unwrap();
    let mut stamp = crate::source_stamp(&path).unwrap();
    let kept = cache(directory.path());
    // A cut inside a compaction replay may fail until its boundary arrives.
    // The on-disk pass must still resume, including its saved original parents.
    let _ = resume::parse(&path, provider, &mut stamp, &kept);
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(then.as_bytes())
        .unwrap();
    let mut stamp = crate::source_stamp(&path).unwrap();
    let resumed = resume::parse(&path, provider, &mut stamp, &kept);
    let used = resumed.as_ref().is_ok_and(|(_, read)| read.resumed);
    let resumed = resumed.map(|(parsed, _)| parsed);
    let resumed = outcome(resumed);
    assert_eq!(resumed, whole(&path, provider));
    used && resumed["chat"].is_object()
}

fn claude_record(index: usize, kind: u8, switch: usize) -> String {
    let uuid = format!("u{index}");
    let parent = index.checked_sub(1).map(|parent| format!("u{parent}"));
    // A session that continues another changes its ID once.
    let session = if index >= switch {
        "thread-2"
    } else {
        "thread"
    };
    let record = match kind % 10 {
        // A replayed record repeats an earlier one, as compaction does.
        6 => serde_json::json!({"type":"user","sessionId":session,"uuid":format!("u{}", index / 2),
            "parentUuid":(index / 2).checked_sub(1).map(|parent| format!("u{parent}")),
            "message":{"role":"user","content":format!("request {}", index / 2)}}),
        7 => serde_json::json!({"type":"system","subtype":"compact_boundary","uuid":uuid,"sessionId":session,
            "parentUuid":null,"logicalParentUuid":parent,
            "compactMetadata":{"preservedSegment":{"headUuid":"u0","tailUuid":parent,"anchorUuid":uuid}}}),
        0 => serde_json::json!({"type":"user","sessionId":"thread","uuid":uuid,"parentUuid":parent,
            "cwd":"/work/app","timestamp":"2026-12-01T10:00:00Z",
            "message":{"role":"user","content":format!("request {index}")}}),
        1 => serde_json::json!({"type":"assistant","sessionId":"thread","uuid":uuid,"parentUuid":parent,
            "message":{"role":"assistant","model":"model-a","content":[{"type":"text","text":format!("answer {index}")},
                {"type":"tool_use","id":format!("call{index}"),"name":"Bash","input":{"command":"ls"}}]}}),
        2 => serde_json::json!({"type":"user","sessionId":"thread","uuid":uuid,"parentUuid":parent,
            "message":{"role":"user","content":[{"type":"tool_result","tool_use_id":format!("call{}", index.saturating_sub(1)),"content":"listing"}]}}),
        3 => serde_json::json!({"type":"progress","sessionId":"thread","uuid":uuid,"parentUuid":parent}),
        4 => serde_json::json!({"type":"custom-title","customTitle":format!("Title {index}"),"sessionId":"thread"}),
        // A message the person sent while the agent worked, delivered here.
        8 => serde_json::json!({"type":"attachment","sessionId":"thread","uuid":uuid,"parentUuid":parent,
            "timestamp":"2026-12-01T10:00:01Z","attachment":{"type":"queued_command","commandMode":"prompt",
                "prompt":format!("meanwhile {index}"),"origin":{"kind":"human"}}}),
        9 => serde_json::json!({"type":"queue-operation","operation":"enqueue","sessionId":"thread",
            "content":format!("meanwhile {}", index + 1)}),
        _ => serde_json::json!({"type":"user","sessionId":"thread","uuid":uuid,"parentUuid":"u0",
            "message":{"role":"user","content":format!("branch {index}")}}),
    }
    .to_string();
    record.replace("\"thread\"", &format!("\"{session}\""))
}

fn codex_record(index: usize, kind: u8) -> String {
    match kind % 5 {
        0 if index == 0 => serde_json::json!({"type":"session_meta","payload":{"id":"thread","cwd":"/work/app","source":"cli"}}),
        0 => serde_json::json!({"type":"turn_context","payload":{"turn_id":format!("t{index}"),"model":"model-b"}}),
        1 => serde_json::json!({"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":format!("request {index}")}]}}),
        2 => serde_json::json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":format!("answer {index}")}]}}),
        3 => serde_json::json!({"type":"event_msg","payload":{"type":"agent_message","message":format!("answer {}", index.saturating_sub(1))}}),
        _ => serde_json::json!({"type":"response_item","payload":{"type":"function_call","name":"shell","call_id":format!("c{index}"),"arguments":"{}"}}),
    }
    .to_string()
}

/// Any history, cut after any record, with or without a record still being
/// written and with corrupt records anywhere.
#[test]
fn a_resumed_read_equals_a_whole_read() {
    let history = (
        any::<bool>(),
        proptest::collection::vec(any::<u8>(), 1..24),
        0usize..24,
        0usize..40,
        proptest::option::of(0usize..24),
        0usize..32,
    );
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 256,
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    let resumed = std::cell::Cell::new(0);
    runner
        .run(&history, |(codex, kinds, cut, partial, corrupt, switch)| {
            let provider = if codex {
                Provider::Codex
            } else {
                Provider::ClaudeCode
            };
            let mut lines: Vec<String> = kinds
                .iter()
                .enumerate()
                .map(|(index, kind)| {
                    if codex {
                        codex_record(index, *kind)
                    } else {
                        claude_record(index, *kind, switch)
                    }
                })
                .collect();
            if let Some(at) = corrupt.filter(|at| *at < lines.len()) {
                lines[at] = "{not json".to_owned();
            }
            let text = lines
                .iter()
                .map(|line| {
                    line.clone()
                        + "
"
                })
                .collect::<String>();
            let cut = lines[..cut.min(lines.len())]
                .iter()
                .map(|line| line.len() + 1)
                .sum::<usize>();
            // The first read may end inside a record still being written.
            let split = (cut + partial).min(text.len());
            if check(provider, &text[..split], &text[split..]) {
                resumed.set(resumed.get() + 1);
            }
            Ok(())
        })
        .unwrap();
    // Most cases resumed a read and produced a chat.
    assert!(resumed.get() > 64, "{}", resumed.get());
}

#[test]
fn the_repository_fixtures_resume_after_every_record() {
    for (name, provider) in [
        ("claude-native-tools-2.1.296.jsonl", Provider::ClaudeCode),
        ("codex-native-tools-0.160.1.jsonl", Provider::Codex),
        ("codex-native-migration-0.159.2.jsonl", Provider::Codex),
        ("codex-native-lifecycle-only-0.159.2.jsonl", Provider::Codex),
    ] {
        let text = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures")
                .join(name),
        )
        .unwrap();
        let mut cut = 0;
        for line in text.split_inclusive('\n') {
            cut += line.len();
            check(provider, &text[..cut], &text[cut..]);
        }
    }
}

/// A file rewritten where the last read stopped, or at its start, is read
/// whole: its kept bytes no longer hold.
#[test]
fn a_rewritten_file_is_read_whole() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.jsonl");
    let text = (0..6)
        .map(|index| claude_record(index, 0, usize::MAX) + "\n")
        .collect::<String>();
    std::fs::write(&path, &text).unwrap();
    let mut stamp = crate::source_stamp(&path).unwrap();
    let kept = cache(directory.path());
    resume::parse(&path, Provider::ClaudeCode, &mut stamp, &kept).unwrap();
    // Same length, one byte different just before the offset.
    let rewritten = text.replace("request 5", "request 6");
    std::fs::write(&path, &rewritten).unwrap();
    let mut stamp = crate::source_stamp(&path).unwrap();
    let (resumed, read) = resume::parse(&path, Provider::ClaudeCode, &mut stamp, &kept).unwrap();
    assert!(!read.resumed);
    assert_eq!(described(&resumed), whole(&path, Provider::ClaudeCode));
    // The rewrite is in what was read: a resumed read would still say 5.
    assert!(described(&resumed).to_string().contains("request 6"));
}

/// A compaction replay, resumed between any two of its records: the replay's
/// anchor, duplicates and boundary carry across the snapshot.
#[test]
fn a_compaction_replay_resumes_after_every_record() {
    let user = |uuid: &str, parent: Option<&str>, text: &str| {
        serde_json::json!({"type":"user","sessionId":"copied-thread","uuid":uuid,
            "parentUuid":parent,"message":{"role":"user","content":text}})
        .to_string()
    };
    let lines = [
        user("root", None, "root sentinel"),
        user("omitted", Some("root"), "omitted sentinel"),
        user("answer", Some("omitted"), "answer sentinel"),
        user("tail", Some("answer"), "tail sentinel"),
        user("root", None, "root sentinel"),
        user("answer", Some("root"), "answer sentinel"),
        serde_json::json!({"type":"system","subtype":"compact_boundary","uuid":"boundary",
            "sessionId":"copied-thread","parentUuid":null,"logicalParentUuid":"tail",
            "compactMetadata":{"preservedSegment":{"headUuid":"answer","tailUuid":"tail","anchorUuid":"summary"}}})
        .to_string(),
        user("summary", Some("boundary"), "summary sentinel"),
        user("after", Some("summary"), "after sentinel"),
    ];
    let text = lines
        .iter()
        .map(|line| {
            line.clone()
                + "
"
        })
        .collect::<String>();
    let mut cut = 0;
    let mut resumed = 0;
    for line in text.split_inclusive('\n') {
        cut += line.len();
        resumed += usize::from(check(Provider::ClaudeCode, &text[..cut], &text[cut..]));
    }
    assert!(resumed >= lines.len() - 1);
}

/// Messages sent while the agent worked, resumed between any two records:
/// between a message's queueing and its delivery, and between deliveries.
#[test]
fn queued_messages_resume_after_every_record() {
    let mut text = String::new();
    for line in crate::native_tests::queued::mid_turn() {
        text.push_str(&line.to_string());
        text.push('\n');
    }
    let mut cut = 0;
    let mut resumed = 0;
    for line in text.split_inclusive('\n') {
        cut += line.len();
        resumed += usize::from(check(Provider::ClaudeCode, &text[..cut], &text[cut..]));
    }
    assert!(resumed >= text.lines().count() - 1, "{resumed}");
}
