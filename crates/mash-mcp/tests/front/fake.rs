//! A fake back end: this test executable started as `__mcp-back-end`, by the
//! installed script `MASH_FAKE_PROGRAM` names. A file beside that script says
//! which build it plays, so a test upgrades it by writing that file and
//! replacing the script.
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The builds a fake can play.
pub const ONE: &str = "v1";
pub const TWO: &str = "v2";
/// Exits at once, as a build that cannot read the configuration does.
pub const BROKEN: &str = "broken";
pub const BROKEN_MESSAGE: &str = "unknown field `time_zone`, expected `executable`";

/// Names the installed program the fake was started as.
pub const PROGRAM: &str = "MASH_FAKE_PROGRAM";

pub fn behaviour_file(program: &Path) -> PathBuf {
    program.with_extension("behaviour")
}

pub fn writes_file(program: &Path) -> PathBuf {
    program.with_extension("writes")
}

pub fn serve() -> std::process::ExitCode {
    let program = PathBuf::from(std::env::var_os(PROGRAM).unwrap());
    let build = std::fs::read_to_string(behaviour_file(&program)).unwrap();
    let build = build.trim().to_owned();
    if build == BROKEN {
        eprintln!("mash: {BROKEN_MESSAGE}");
        return std::process::ExitCode::from(9);
    }
    let output = Arc::new(Mutex::new(std::io::stdout()));
    let writes = Arc::new(Mutex::new(writes_file(&program)));
    let mut calls = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let message: Value = serde_json::from_str(&line).unwrap();
        let id = message["id"].clone();
        let answer = |result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result});
        match message["method"].as_str() {
            Some("initialize") => send(
                &output,
                &answer(json!({
                    "protocolVersion": message["params"]["protocolVersion"],
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "fake", "version": build},
                })),
            ),
            Some("tools/list") => {
                let mut names = vec!["help", "slow", "write", "crash"];
                if build == TWO {
                    names.push("fresh");
                }
                let tools: Vec<Value> = names
                    .into_iter()
                    .map(|name| json!({"name": name, "inputSchema": {"type": "object"}}))
                    .collect();
                send(&output, &answer(json!({"tools": tools})));
            }
            Some("tools/call") => {
                let (output, writes, build) = (output.clone(), writes.clone(), build.clone());
                calls.push(std::thread::spawn(move || {
                    call(&message, &output, &writes, &build);
                }));
            }
            _ => {}
        }
    }
    // Like Mash, finish the calls already accepted before exiting.
    for call in calls {
        let _ = call.join();
    }
    std::process::ExitCode::SUCCESS
}

fn call(message: &Value, output: &Mutex<std::io::Stdout>, writes: &Mutex<PathBuf>, build: &str) {
    let params = &message["params"];
    let arguments = &params["arguments"];
    let pause = Duration::from_millis(arguments["ms"].as_u64().unwrap_or(0));
    let text = match params["name"].as_str().unwrap_or_default() {
        "help" => format!("fake {build}"),
        "slow" => {
            let token = &params["_meta"]["progressToken"];
            if !token.is_null() {
                send(
                    output,
                    &json!({"jsonrpc": "2.0", "method": "notifications/progress",
                        "params": {"progressToken": token, "progress": 1}}),
                );
            }
            std::thread::sleep(pause);
            format!("{build} slow")
        }
        "write" => {
            // Writes are serialized, as Mash's are.
            let path = writes.lock().unwrap();
            std::thread::sleep(pause);
            let name = arguments["name"].as_str().unwrap_or_default();
            let mut log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&*path)
                .unwrap();
            writeln!(log, "{build} {name}").unwrap();
            format!("{build} wrote {name}")
        }
        "crash" => std::process::exit(3),
        "fresh" if build == TWO => format!("{build} fresh"),
        other => {
            send(
                output,
                &json!({"jsonrpc": "2.0", "id": message["id"], "result": {
                    "content": [{"type": "text", "text": format!("no tool {other}")}], "isError": true}}),
            );
            return;
        }
    };
    send(
        output,
        &json!({"jsonrpc": "2.0", "id": message["id"], "result": {
            "content": [{"type": "text", "text": text}]}}),
    );
}

fn send(output: &Mutex<std::io::Stdout>, message: &Value) {
    let mut output = output.lock().unwrap();
    writeln!(output, "{message}").unwrap();
    output.flush().unwrap();
}
