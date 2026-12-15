//! Questions through the ladder against a real service: a chat is indexed and
//! annotated by a made-up model service, then questions run their checked
//! plans through the service's validated SQL path and builder, the Insights
//! runtime groups what they found, an agent gets the evidence, the model
//! writes a cited answer, reading chats waits for an approved estimate, and
//! each question lands in the service's usage log.
use super::support::{HANG_GUARD, mash_command, mash_process};
use mash_app::analytics::QueryScope;
use mash_app::core::questions::{self, Asked, Plan, Reader, Request, answer::StepState};
use mash_app::shared::protocol::questions::Surface;
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// The model's answer to a question: one part citing the first item and
/// the first figure it was shown, with the figure's value as given.
pub(super) fn answered(input: &Value) -> Value {
    let steps = input["steps"].as_array().cloned().unwrap_or_default();
    let item = steps.iter().find_map(|step| {
        step["items"]
            .as_array()
            .and_then(|items| items.first().cloned())
    });
    let figure = steps.iter().find_map(|step| {
        step["figures"]
            .as_array()
            .and_then(|figures| figures.first().cloned())
    });
    let mut text = "The fixture parser was repaired".to_owned();
    if let Some(figure) = &figure {
        let _ = write!(
            text,
            " over {} {}",
            figure["value"],
            figure["unit"].as_str().unwrap_or("")
        );
    }
    text.push('.');
    json!({
        "parts": [{
            "text": text,
            "cites": item.iter().map(|item| item["handle"].clone()).collect::<Vec<_>>(),
            "figures": figure.iter().map(|figure| figure["handle"].clone()).collect::<Vec<_>>(),
        }],
        "unrecorded": ["Work done outside the agents' chats."],
    })
}

/// The model's plan: the example plan for where the person got stuck, with
/// goals instead of friction, which the fixture has none of.
pub(super) fn planned() -> Value {
    json!({"steps": [
        {"id": "goals", "need": "what each chat set out to do", "proxy": null,
         "method": {"kind": "facts", "facet": "goal", "value": null, "words": [], "chats_from": null}},
        {"id": "reading", "need": "the answer", "proxy": null, "method": {"kind": "read", "of": ["goals"]}}
    ]})
}

fn plan(json: Value) -> Plan {
    serde_json::from_value(json).unwrap()
}

/// The repository's Insights runtime, run through `uv` as a local runtime.
fn runtime(directory: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("insights");
    let path = directory.join("insights-runtime");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\nexec uv run --quiet --frozen --project '{}' python -m mash.insights \"$@\"\n",
            project.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires disposable PostgreSQL and Qdrant, and uv"]
#[expect(
    clippy::too_many_lines,
    reason = "one question's path up the ladder, in order"
)]
async fn questions_climb_the_ladder_cite_their_messages_and_are_logged() {
    let directory = tempfile::tempdir().unwrap();
    let base = super::annotations::model().await;
    let service =
        mash_server::test_support::Service::start_annotating(directory.path(), &base).await;
    let session = directory.path().join("session.jsonl");
    super::annotations::history(&session);
    let mut configuration: toml::Value = toml::from_str(&service.configuration()).unwrap();
    configuration["providers"] = toml::toml! {
        claude-code = { roots = [(session.to_str().unwrap())] }
    }
    .into();
    let executable = runtime(directory.path());
    configuration.as_table_mut().unwrap().insert(
        "analytics".into(),
        toml::toml! { executable = (executable.to_str().unwrap()) }.into(),
    );
    let config = directory.path().join("node.toml");
    std::fs::write(&config, toml::to_string(&configuration).unwrap()).unwrap();
    let indexing = config.clone();
    let indexed = tokio::task::spawn_blocking(move || {
        mash_command()
            .arg("--config")
            .arg(&indexing)
            .args(["index", "--all-history"])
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

    // Annotate the chat through the dashboard's relay, as the person would.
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
    let target = json!({"chats": [{"id": "thread", "node": node}], "retry_failed": false});
    let estimate: Value = client
        .post(format!("{url}/api/annotations/estimate"))
        .header("origin", &url)
        .json(&target)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let mut start = target.clone();
    start["token"] = estimate["token"].clone();
    let started = client
        .post(format!("{url}/api/annotations/start"))
        .header("origin", &url)
        .json(&start)
        .send()
        .await
        .unwrap();
    assert!(started.status().is_success());
    loop {
        let status: Value = client
            .get(format!("{url}/api/annotations/run"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if status["run"]["state"] != "running" {
            assert_eq!(status["run"]["state"], "finished", "{status}");
            break;
        }
        assert!(
            began.elapsed() < Duration::from_secs(120),
            "the run did not end"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let _ = dash.kill();
    let _ = dash.wait();

    let configuration = mash_app::config::load(Some(&config)).unwrap();
    let agent = || Asked {
        surface: Surface::Agent,
        keep: None,
    };
    // An agent's plan: notes, topics and time, grouped, then its own reading.
    let found = questions::answer(
        &configuration,
        Request {
            question: "What did I work on, and how long did it take?".into(),
            nodes: None,
            scope: QueryScope::default(),
            time_zone: Some("Europe/Berlin".into()),
            plan: Some(plan(json!({"steps": [
                {"id": "saved", "need": "saved notes", "method": {"kind": "memory", "words": ["fixture"]}},
                {"id": "goals", "need": "what each chat set out to do", "method": {"kind": "facts", "facet": "goal", "words": []}},
                {"id": "topics", "need": "what the chats were about", "method": {"kind": "topics", "words": []}},
                {"id": "notes", "need": "what each chapter did", "method": {"kind": "notes", "note": "sentence", "words": ["fixture"], "chats_from": "goals"}},
                {"id": "time", "need": "active time", "proxy": "time between a session's first and last message", "method": {"kind": "measure", "grain": null, "measures": ["sessions", "active_minutes"], "aggregates": [], "group_by": ["agent"], "per": null, "filters": [], "limit": 5}},
                {"id": "kinds", "need": "the kinds of work", "method": {"kind": "group", "of": "topics"}},
                {"id": "reading", "need": "the answer", "method": {"kind": "read", "of": ["goals", "notes", "kinds"]}},
                {"id": "outside", "need": "work outside the chats", "method": {"kind": "unrecorded", "what": "meetings"}}
            ]}))),
            approved: None,
        },
        &Reader::Caller,
        agent(),
    )
    .await
    .unwrap();
    let step = |id: &str| found.steps.iter().find(|step| step.id == id).unwrap();
    for id in ["goals", "topics", "notes", "time", "kinds"] {
        assert_eq!(
            step(id).state,
            StepState::Done,
            "{id}: {:?}",
            step(id).reason
        );
    }
    assert_eq!(step("reading").state, StepState::Yours);
    let goal = &step("goals").items[0];
    assert_eq!(goal.chat_id.as_deref(), Some("thread"));
    assert!(goal.message_id.is_some() && goal.node.as_deref() == Some(node.as_str()));
    assert_eq!(
        step("topics").figures.len(),
        2,
        "{:?}",
        step("topics").figures
    );
    assert_ne!(step("notes").items.len(), 0);
    assert!(
        step("time")
            .figures
            .iter()
            .any(|figure| figure.unit == "minutes")
    );
    assert!(step("time").proxy.is_some());
    assert_eq!(found.unrecorded, ["meetings"]);
    let annotations = found
        .coverage
        .iter()
        .find(|field| field.field == "annotations")
        .unwrap();
    assert_eq!((annotations.chats, annotations.current), (1, 1));
    assert!(found.parts.is_empty() && found.source_revision.is_some());
    assert!(found.how.iter().any(|line| line.rung == 1 && line.proxy));

    // The configured model writes the answer, cited, its number a figure's.
    let model = || {
        Reader::Model(questions::Model {
            base_url: base.clone(),
            token: "fixture-key".into(),
            model: "fixture/model".into(),
            reasoning_effort: None,
        })
    };
    let written = questions::answer(
        &configuration,
        Request {
            question: "How long did the fixture work take?".into(),
            nodes: None,
            scope: QueryScope::default(),
            time_zone: None,
            plan: Some(plan(json!({"steps": [
                {"id": "time", "need": "active time", "method": {"kind": "measure", "grain": null, "measures": ["active_minutes"], "aggregates": [], "group_by": [], "per": null, "filters": [], "limit": 1}},
                {"id": "goals", "need": "the goal", "method": {"kind": "facts", "facet": "goal", "words": []}}
            ]}))),
            approved: None,
        },
        &model(),
        agent(),
    )
    .await
    .unwrap();
    assert_eq!(written.parts.len(), 1, "{:?}", written.parts);
    assert_eq!(
        written.parts[0].citations[0].chat_id.as_deref(),
        Some("thread")
    );
    assert_eq!(written.spend.requests, 1);
    assert_eq!(
        written.how.last().unwrap().label,
        "Worded by a model from the evidence above"
    );

    // Without a plan, the configured model writes one, checked like any other.
    let drafted = questions::answer(
        &configuration,
        Request {
            question: "What did I set out to do?".into(),
            nodes: None,
            scope: QueryScope::default(),
            time_zone: None,
            plan: None,
            approved: None,
        },
        &model(),
        Asked {
            surface: Surface::Mashy,
            keep: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(drafted.plan, plan(planned()));
    assert_eq!(drafted.spend.requests, 2);
    assert_eq!(drafted.parts.len(), 1);

    // Reading chats waits for the person's approval of exactly what is read.
    let reading = || Request {
        question: "What exactly did I ask for in the fixture chat?".into(),
        nodes: None,
        scope: QueryScope::default(),
        time_zone: None,
        plan: Some(plan(json!({"steps": [
            {"id": "goals", "need": "the chat", "method": {"kind": "facts", "facet": "goal", "words": []}},
            {"id": "lines", "need": "the person's own words", "method": {"kind": "read_chats", "chats_from": "goals", "chats": 1}}
        ]}))),
        approved: None,
    };
    let waiting = questions::answer(&configuration, reading(), &model(), agent())
        .await
        .unwrap();
    let estimate = waiting.pending.clone().expect("an estimate");
    assert_eq!(estimate.chats, 1);
    assert!(waiting.parts.is_empty() && waiting.spend.requests == 0);
    let read = questions::answer(
        &configuration,
        Request {
            approved: Some(estimate.token.clone()),
            ..reading()
        },
        &model(),
        agent(),
    )
    .await
    .unwrap();
    assert!(read.pending.is_none());
    let lines = &read.steps[1].items;
    assert!(
        lines
            .iter()
            .any(|line| line.value.as_deref() == Some("person"))
    );
    assert_eq!(read.parts.len(), 1);
    // A token for other words is no approval.
    let refused = questions::answer(
        &configuration,
        Request {
            approved: Some("0".repeat(64)),
            ..reading()
        },
        &model(),
        agent(),
    )
    .await
    .unwrap();
    assert!(refused.pending.is_some());

    // Each question is in the service's usage log with its steps.
    let logged = loop {
        let rows = mash_app::core::insights::run(
            &configuration,
            mash_app::core::insights::Request::Query(mash_app::core::insights::Query {
                nodes: None,
                selection: None,
                sql: "SELECT parameters FROM usage WHERE operation = 'question'".into(),
                parameters: std::collections::BTreeMap::default(),
                limits: mash_app::core::insights::Limits::default(),
                chart: None,
            }),
        )
        .await
        .unwrap();
        let mash_app::core::insights::Response::Query(rows) = rows else {
            panic!("rows");
        };
        if rows.rows.len() >= 6 {
            break rows;
        }
        assert!(
            began.elapsed() < Duration::from_secs(180),
            "questions were not logged"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let text = serde_json::to_string(&logged.rows).unwrap();
    assert!(
        text.contains("read_chats") && text.contains("waiting") && text.contains("model"),
        "{text}"
    );
    service.cleanup().await;
}
