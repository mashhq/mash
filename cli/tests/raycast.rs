use super::*;

/// The Raycast extension is a separate program, released on its own, that
/// runs `mash` and reads the JSON it prints. `raycast/contract.json` lists
/// the commands it runs and the fields it reads; this runs each command
/// against a real index and checks that every field is there with its type.
/// The extension's own tests check that it asks for nothing outside the file.
/// A failure here means a change would break extensions already installed:
/// see `docs/internal/raycast-contract.md`.
fn contract() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("raycast/contract.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Every value `path` leads to in `value`; `None` where the path stops short
/// because a key is absent or null. `rows[].id` leads to each row's `id`, and
/// to nothing when there are no rows.
fn reach<'a>(value: &'a Value, path: &[&str], found: &mut Vec<Option<&'a Value>>) {
    let Some((segment, rest)) = path.split_first() else {
        found.push(Some(value));
        return;
    };
    let key = segment.strip_suffix("[]").unwrap_or(segment);
    match value.get(key) {
        None | Some(Value::Null) => found.push(None),
        Some(Value::Array(items)) if segment.ends_with("[]") => {
            for item in items {
                reach(item, rest, found);
            }
        }
        Some(_) if segment.ends_with("[]") => found.push(None),
        Some(next) => reach(next, rest, found),
    }
}

/// What in `answer` departs from the contract's `shape`.
fn departures(shape: &Value, answer: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let fields = |name: &str| shape[name].as_object().cloned().unwrap_or_default();
    for (required, fields) in [(true, fields("required")), (false, fields("optional"))] {
        for (path, wanted) in &fields {
            let wanted = wanted.as_str().unwrap();
            let mut found = Vec::new();
            reach(answer, &path.split('.').collect::<Vec<_>>(), &mut found);
            for value in found {
                match value {
                    None if required => problems.push(format!("{path} is missing")),
                    Some(value) if wanted != "any" && kind(value) != wanted => {
                        problems.push(format!("{path} is {}, not {wanted}", kind(value)));
                    }
                    _ => {}
                }
            }
        }
    }
    for (path, allowed) in &fields("values") {
        let mut found = Vec::new();
        reach(answer, &path.split('.').collect::<Vec<_>>(), &mut found);
        for value in found.into_iter().flatten() {
            if !allowed.as_array().unwrap().contains(value) {
                problems.push(format!(
                    "{path} is {value}, which the extension does not know"
                ));
            }
        }
    }
    problems.sort();
    problems.dedup();
    problems
}

/// The command's arguments with its placeholders filled in.
fn arguments(command: &Value, fill: &[(&str, &str)]) -> Vec<String> {
    command["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|argument| {
            let argument = argument.as_str().unwrap();
            fill.iter()
                .find(|(name, _)| argument == format!("{{{name}}}"))
                .map_or(argument, |(_, value)| value)
                .to_owned()
        })
        .collect()
}

fn mash(base: &[String], arguments: &[String]) -> std::process::Output {
    Command::cargo_bin("mash")
        .unwrap()
        .args(base)
        .args(arguments)
        .env("MASH_CLIENT", "raycast")
        .output()
        .unwrap()
}

/// Save one memory through the MCP server, the only way to make one, so
/// `mash memory` has a row to check. It cites the message `cited`, which
/// says "invoice exports".
fn remember(base: &[String], cited: &str) {
    use std::io::{BufRead, Write};
    let mut server = std::process::Command::new(assert_cmd::cargo::cargo_bin("mash"))
        .args(base)
        .arg("mcp")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = server.stdin.take().unwrap();
    let answers = std::io::BufReader::new(server.stdout.take().unwrap()).lines();
    for message in [
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-03-26", "capabilities": {},
            "clientInfo": {"name": "raycast-contract-test", "version": "1"}}}),
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "record", "arguments": {
                "operation_id": "raycast-contract", "action": "create",
                "scope": {"kind": "personal"}, "kind": "note", "state": "active", "recorded_by": "user", "review": "established",
                "evidence": [{"message_id": cited, "quote": "invoice exports",
                    "purpose": "endorsement"}],
                "statement": "Invoice exports run nightly."}}}),
    ] {
        writeln!(stdin, "{message}").unwrap();
    }
    stdin.flush().unwrap();
    let saved = answers
        .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap())
        .find(|answer| answer["id"] == 2)
        .expect("the record call is answered");
    assert_ne!(saved["result"]["isError"], true, "{saved}");
    drop(stdin);
    server.wait().unwrap();
}

#[test]
fn mash_answers_every_command_the_raycast_extension_runs_with_the_fields_it_reads() {
    let (directory, base) = streaming::indexed();
    let contract = contract();
    let found = run_json(
        &[&base[..], &["search".into(), "invoice exports".into()]]
            .concat()
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
    let mut message_id = found["results"][0]["matches"][0]["message_id"]
        .as_str()
        .unwrap()
        .to_owned();
    remember(&base, &message_id);
    for command in contract["commands"].as_array().unwrap() {
        let name = command["name"].as_str().unwrap();
        let fill = [
            ("query", "invoice exports"),
            ("message_id", message_id.as_str()),
            ("node", "another-machine"),
            ("cursor", "another-machine:0"),
        ];
        let output = mash(&base, &arguments(command, &fill));
        let printed = String::from_utf8(output.stdout.clone()).unwrap();
        if command["needs"] == "shared" {
            // This index has joined no shared one. Mash must still accept the
            // arguments and say why it cannot answer, in the error's shape.
            let error: Value = serde_json::from_slice(&output.stderr)
                .or_else(|_| serde_json::from_str(&printed))
                .unwrap_or_else(|_| panic!("{name}: {output:?}"));
            assert_eq!(
                departures(&contract["answers"]["error"], &error),
                Vec::<String>::new(),
                "{name}: {error}"
            );
            assert_ne!(error["error"]["kind"], "usage", "{name}: {error}");
            continue;
        }
        assert!(output.status.success(), "{name}: {output:?}");
        let answers: Vec<Value> = if command["output"] == "lines" {
            printed
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect()
        } else {
            vec![serde_json::from_str(&printed).unwrap()]
        };
        let shape = &contract["answers"][command["answer"].as_str().unwrap()];
        for answer in &answers {
            assert_eq!(
                departures(shape, answer),
                Vec::<String>::new(),
                "{name}: {answer}"
            );
        }
        // A check of each row's fields means nothing without a row.
        let last = answers.last().unwrap();
        let rows = last[shape["rows"].as_str().unwrap()].as_array().unwrap();
        assert!(!rows.is_empty(), "{name} listed nothing: {last}");
        if command["answer"] == "search" {
            assert_eq!(last["done"], true, "{name}: {last}");
            message_id = rows[0]["matches"][0]["message_id"]
                .as_str()
                .unwrap()
                .to_owned();
        }
    }
    // The extension's calls are told apart in the usage log by its name.
    let usage = rusqlite::Connection::open(directory.path().join("usage.sqlite3")).unwrap();
    let named: i64 = usage
        .query_row(
            "SELECT COUNT(*) FROM calls WHERE surface = 'cli' AND client = ?1",
            [contract["environment"]["MASH_CLIENT"].as_str().unwrap()],
            |row| row.get(0),
        )
        .unwrap();
    let commands = contract["commands"].as_array().unwrap().len();
    assert_eq!(usize::try_from(named).unwrap(), commands);
    cleanup_local_gold(&directory.path().join("index.sqlite3"), "local");
}

#[test]
fn the_contract_check_notices_a_missing_a_mistyped_and_an_unknown_value() {
    let shape = serde_json::json!({
        "required": {"rows": "array", "rows[].id": "string"},
        "optional": {"rows[].node": "string", "next": "number"},
        "values": {"rows[].state": ["done"]}
    });
    let good =
        serde_json::json!({"rows": [{"id": "a", "node": null, "state": "done"}], "extra": 1});
    assert_eq!(departures(&shape, &good), Vec::<String>::new());
    assert_eq!(
        departures(&shape, &serde_json::json!({"rows": []})),
        Vec::<String>::new()
    );
    let bad = serde_json::json!({"rows": [{"node": 4, "state": "new"}, {"id": 7}], "next": "2"});
    assert_eq!(
        departures(&shape, &bad),
        [
            "next is string, not number",
            "rows[].id is missing",
            "rows[].id is number, not string",
            "rows[].node is number, not string",
            "rows[].state is \"new\", which the extension does not know",
        ]
    );
    assert_eq!(
        departures(&shape, &serde_json::json!({})),
        ["rows is missing", "rows[].id is missing"]
    );
}
