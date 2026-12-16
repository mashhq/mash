//! The `mash` executable against the contract every running `mash mcp` front
//! holds it to (`crates/mash-mcp/front.json`): it starts as a back end with
//! the listed argument and options, answers `initialize` in time, writes
//! nothing but JSON-RPC, and serves the tools the front relies on. The front
//! side is checked in `crates/mash-mcp/src/front/tests.rs`; its upgrades in
//! `crates/mash-mcp/tests/front/`.
use super::{Value, mash_process};
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::process::Stdio;
use std::sync::mpsc::channel;
use std::time::Duration;

fn contract() -> Value {
    serde_json::from_str(include_str!("../../crates/mash-mcp/front.json")).unwrap()
}

/// Starts `mash` with `arguments` in a home of its own, initializes it, and
/// returns the answers to `requests` (each given its index plus one as id)
/// and the time `initialize` took.
fn session(arguments: &[&str], requests: &[Value]) -> (Vec<Value>, Duration) {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("node.toml");
    let models = home.path().join("models");
    let mut child = mash_process()
        .args(arguments)
        .arg("--config")
        .arg(&config)
        .arg("--models-dir")
        .arg(&models)
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let (sender, messages) = channel();
    std::thread::spawn(move || {
        for line in output.lines() {
            let Ok(line) = line else { break };
            let message: Value = serde_json::from_str(&line)
                .unwrap_or_else(|_| panic!("standard output carries only JSON-RPC: {line}"));
            assert_eq!(message["jsonrpc"], "2.0");
            if sender.send(message).is_err() {
                break;
            }
        }
    });
    let bound = Duration::from_secs(
        contract()["handshake"]["answer_within_seconds"]
            .as_u64()
            .unwrap(),
    );
    let started = std::time::Instant::now();
    let mut send = |message: &Value| {
        writeln!(input, "{message}").unwrap();
        input.flush().unwrap();
    };
    send(
        &json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "front-contract", "version": "1"}}}),
    );
    let answer = |id: usize, wait: Duration| loop {
        let message: Value = messages.recv_timeout(wait).expect("an answer");
        if message["id"] == id && message.get("method").is_none() {
            break message;
        }
    };
    let initialized = answer(0, bound);
    let took = started.elapsed();
    assert!(
        initialized["result"]["serverInfo"].is_object(),
        "{initialized}"
    );
    send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let mut answers = Vec::new();
    for (index, request) in requests.iter().enumerate() {
        let mut request = request.clone();
        request["jsonrpc"] = json!("2.0");
        request["id"] = json!(index + 1);
        send(&request);
        answers.push(answer(index + 1, Duration::from_secs(60)));
    }
    drop(send);
    drop(input);
    assert!(child.wait().unwrap().success());
    (answers, took)
}

fn names(listed: &Value) -> Vec<String> {
    listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

fn help(through_mash_call: bool) -> Value {
    if through_mash_call {
        json!({"method": "tools/call", "params": {"name": "mash_call", "arguments": {"tool": "help"}}})
    } else {
        json!({"method": "tools/call", "params": {"name": "help", "arguments": {}}})
    }
}

#[test]
fn mash_starts_as_the_back_end_the_contract_describes() {
    let contract = contract();
    let argument = contract["launch"]["argument"].as_str().unwrap();
    let list = json!({"method": "tools/list"});
    for lean in [false, true] {
        let arguments: Vec<&str> = if lean {
            vec![argument, "--lean"]
        } else {
            vec![argument]
        };
        let (answers, took) = session(&arguments, &[list.clone(), help(false)]);
        let tools = names(&answers[0]);
        for needed in contract["back_end_tools"].as_array().unwrap() {
            assert!(
                tools.iter().any(|tool| tool == needed),
                "{needed} in {tools:?}"
            );
        }
        // A back end offers its own tools; mash_call belongs to the front.
        assert!(!tools.iter().any(|tool| tool == "mash_call"));
        assert_ne!(answers[1]["result"]["isError"], true, "{}", answers[1]);
        assert!(
            took.as_secs()
                < contract["handshake"]["answer_within_seconds"]
                    .as_u64()
                    .unwrap()
        );
    }
}

#[test]
fn mash_mcp_fronts_for_the_installed_build_and_offers_mash_call() {
    let (answers, _) = session(&["mcp"], &[json!({"method": "tools/list"}), help(true)]);
    let tools = names(&answers[0]);
    assert_eq!(tools.last().map(String::as_str), Some("mash_call"));
    assert!(tools.iter().any(|tool| tool == "help"));
    let listed = answers[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(json!([listed]), contract()["tools"]);
    assert_ne!(answers[1]["result"]["isError"], true, "{}", answers[1]);
}
