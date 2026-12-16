//! A run through the dashboard's relay, end to end: a real `mash dash`
//! relays an estimate, a start, the run's progress, a chat's notes, a
//! correction and Summarize to the service, which annotates with a made-up
//! model service in both passes and keeps what passed.
use super::support::{HANG_GUARD, mash_command, mash_process};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// A model service that answers each pass from what it is sent.
pub(super) async fn model() -> String {
    use axum::{Json, Router, routing::post};
    let text = |content: &Value| {
        content.as_str().map_or_else(
            || {
                content
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|block| block["text"].as_str())
                    .collect()
            },
            str::to_owned,
        )
    };
    let app = Router::new().route(
        "/chat/completions",
        post(move |Json(body): Json<Value>| async move {
            let messages = body["messages"].as_array().cloned().unwrap_or_default();
            let system = text(&messages[0]["content"]);
            let input: Value = serde_json::from_str(&text(&messages[1]["content"])).unwrap();
            let reply = if system.contains("You plan how Mash answers") {
                super::questions::planned()
            } else if system.contains("answer a person's question") {
                super::questions::answered(&input)
            } else if system.contains("extract claims") {
                super::questions::extracted(&input)
            } else if system.contains("decide which parts") {
                super::questions::judged(&input)
            } else if system.contains("note of one chapter") {
                let line = input["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|line| line["by"] == "person")
                    .cloned()
                    .unwrap();
                let quote: String = line["text"].as_str().unwrap().chars().take(20).collect();
                json!({"summary": [{"statement": "The person asked for the fixture change.",
                                    "line": line["ref"], "quote": quote.trim()}],
                       "friction": [], "choices": []})
            } else {
                let chapters = input["chapters"].as_array().unwrap();
                let first = chapters[0]["items"][0]["id"].clone();
                let end = input["ending"].as_array().unwrap().last().unwrap();
                let shown: String = end["text"].as_str().unwrap().chars().take(20).collect();
                json!({
                    "goal": {"category": "fix_bug", "statement": "The person set out to fix the fixture.", "cites": [first]},
                    "outcome": {"value": "done", "statement": "The fixture change was finished.",
                                "line": end["ref"], "quote": shown.trim(), "cites": []},
                    "summary": [{"statement": "The person had the fixture fixed and documented.", "cites": [first]}],
                    "chapters": chapters.iter().map(|chapter| json!({
                        "n": chapter["n"], "title": format!("Fixture part {}", chapter["n"]),
                        "description": "The fixture was worked on."})).collect::<Vec<_>>(),
                    "friction": [], "choices": [],
                    "topics": [{"phrase": "fixture parser repair", "cites": [first]},
                               {"phrase": "fixture documentation work", "cites": [first]}],
                })
            };
            Json(json!({
                "id": "fixture", "object": "chat.completion", "created": 0, "model": "fixture/model",
                "choices": [{"index": 0, "finish_reason": "stop",
                             "message": {"role": "assistant", "content": reply.to_string()}}],
                "usage": {"prompt_tokens": 500, "completion_tokens": 100, "total_tokens": 600}
            }))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

/// One Claude Code session of fourteen turns in two chapters, five hours
/// apart.
pub(super) fn history(path: &std::path::Path) {
    let mut lines = Vec::new();
    let mut parent: Option<String> = None;
    let mut minute = 0;
    for turn in 0..14 {
        minute += if turn == 7 { 300 } else { 2 };
        for (role, text) in [
            (
                "user",
                format!("please repair part {turn} of the fixture parser"),
            ),
            (
                "assistant",
                format!("Part {turn} of the fixture parser is repaired."),
            ),
        ] {
            minute += 1;
            let uuid = format!("m{}", lines.len());
            let at = format!("2026-12-01T{:02}:{:02}:00Z", 8 + minute / 60, minute % 60);
            let content = if role == "user" {
                json!(text)
            } else {
                json!([{"type": "text", "text": text}])
            };
            lines.push(
                json!({"type": role, "sessionId": "thread", "uuid": uuid, "parentUuid": parent,
                       "timestamp": at, "message": {"role": role, "content": content}})
                .to_string(),
            );
            parent = Some(uuid);
        }
    }
    std::fs::write(path, lines.join("\n") + "\n").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires disposable PostgreSQL and Qdrant"]
#[expect(clippy::too_many_lines, reason = "one run through the relay, in order")]
async fn dashboard_relays_an_annotation_run_its_notes_a_correction_and_titles() {
    let directory = tempfile::tempdir().unwrap();
    let base = model().await;
    let service =
        mash_server::test_support::Service::start_annotating(directory.path(), &base).await;
    let session = directory.path().join("session.jsonl");
    history(&session);
    let mut configuration: toml::Value = toml::from_str(&service.configuration()).unwrap();
    configuration["providers"] = toml::toml! {
        claude-code = { roots = [(session.to_str().unwrap())] }
    }
    .into();
    let config = directory.path().join("node.toml");
    std::fs::write(&config, toml::to_string(&configuration).unwrap()).unwrap();
    // Run off the runtime the service in this process answers on.
    let indexing = config.clone();
    let indexed = tokio::task::spawn_blocking(move || {
        mash_command()
            .arg("--config")
            .arg(&indexing)
            .args(["index", "--all-history"])
            // A loaded machine indexes slowly; the guard is for a hang.
            .timeout(HANG_GUARD * 5)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(
        indexed.status.success(),
        "{}",
        String::from_utf8_lossy(&indexed.stderr)
    );

    let address = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut dash = mash_process()
        .arg("--config")
        .arg(&config)
        .args(["dash", "--listen", &address.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let url = format!("http://{address}");
    let client = reqwest::Client::new();
    let began = Instant::now();
    while client
        .get(format!("{url}/api/annotations/run"))
        .send()
        .await
        .is_err()
    {
        assert!(
            began.elapsed() < Duration::from_secs(60),
            "the dashboard did not start"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let node = service.identity.node_id.clone();
    let post = |path: &str, body: Value| {
        client
            .post(format!("{url}{path}"))
            .header("origin", &url)
            .json(&body)
            .send()
    };
    let target = json!({"chats": [{"id": "thread", "node": node}], "retry_failed": false});
    let estimate: Value = post("/api/annotations/estimate", target.clone())
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(estimate["to_annotate"], 1, "{estimate}");
    assert_eq!(estimate["chapters"], 2, "{estimate}");
    let mut start = target.clone();
    start["token"] = estimate["token"].clone();
    let started = post("/api/annotations/start", start).await.unwrap();
    assert!(started.status().is_success());
    let run = loop {
        let status: Value = client
            .get(format!("{url}/api/annotations/run"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if status["run"]["state"] != "running" {
            break status["run"].clone();
        }
        assert!(
            began.elapsed() < Duration::from_secs(120),
            "the run did not end"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    assert_eq!(
        (
            run["state"].clone(),
            run["done"].clone(),
            run["chapters_done"].clone()
        ),
        (json!("finished"), json!(1), json!(2))
    );

    let read: Value = client
        .get(format!("{url}/api/annotations/chat?id=thread&node={node}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let annotation = &read["annotation"];
    assert_eq!(annotation["annotator_version"], 6);
    assert_eq!(read["chapters"].as_array().unwrap().len(), 2);
    let corrected = post(
        "/api/annotations/correct",
        json!({"operation_id": "click-1", "id": "thread", "node": node,
               "revision": annotation["revision"], "correction": {"kind": "outcome", "value": "partly"}}),
    )
    .await
    .unwrap();
    assert!(corrected.status().is_success());
    let corrected: Value = corrected.json().await.unwrap();
    assert_eq!(corrected["annotation"]["source"], "person");
    // The page that read the notes before is refused.
    let stale = post(
        "/api/annotations/correct",
        json!({"operation_id": "click-2", "id": "thread", "node": node,
               "revision": annotation["revision"], "correction": {"kind": "wrong"}}),
    )
    .await
    .unwrap();
    assert_eq!(stale.status(), reqwest::StatusCode::CONFLICT);
    // The run summarized the chat: its chapters carry the titles it wrote.
    let summarized: Value = client
        .get(format!("{url}/api/chapters?id=thread&node={node}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        summarized["chapters"][0]["title"], "Fixture part 1",
        "{summarized}"
    );
    let _ = dash.kill();
    let _ = dash.wait();
}
