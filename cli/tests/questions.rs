//! Questions through the ladder against a real service: a chat is indexed and
//! annotated by a made-up model service, then questions run their checked
//! plans through the service's validated SQL path and builder, the Insights
//! runtime groups what they found, an agent gets the evidence, the model
//! writes a cited answer, reading chats waits for an approved estimate, and
//! each question lands in the service's usage log. The Insights runtime runs
//! through a shell script, so the test runs where there is one.
#![cfg_attr(
    not(unix),
    expect(
        dead_code,
        reason = "the ladder's test runs the runtime through a shell script"
    )
)]
#[cfg(unix)]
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

/// The model's plan: goals, and claims extracted from them.
pub(super) fn planned() -> Value {
    json!({"interpretation": "What each chat set out to do", "outcome": "answer",
        "slots": {"since": null, "until": null, "projects": [], "agents": [], "machines": []},
        "saved": null, "alternatives": [], "not_modelled": [], "subqueries": [], "reason": null, "nearest": [],
        "steps": [
        {"id": "goals", "need": "what each chat set out to do", "proxy": null,
         "method": {"kind": "facts", "facet": "goal", "value": null, "words": [], "chats_from": null}},
        {"id": "claims", "need": "the answer", "proxy": null, "method": {"kind": "extract", "of": ["goals"], "focus": "what the person set out to do"}}
    ]})
}

/// The model's claims over a batch: one, citing its first item.
pub(super) fn extracted(input: &Value) -> Value {
    let first = input["items"][0]["handle"].clone();
    json!({"claims": [{"statement": "The person had the fixture parser repaired.", "cites": [first]}]})
}

/// The relevance test: every part with text passes, citing its start.
pub(super) fn judged(input: &Value) -> Value {
    let verdicts: Vec<Value> = input["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| {
            let text = part["text"].as_str().unwrap_or_default();
            let line: String = text.chars().take(12).collect();
            json!({"n": part["n"], "relevant": !line.trim().is_empty(), "line": line})
        })
        .collect();
    json!({"verdicts": verdicts})
}

/// A plan answering with `steps`.
fn steps(steps: &Value) -> Plan {
    plan(json!({"interpretation": "what is counted", "outcome": "answer", "steps": steps}))
}

fn plan(json: Value) -> Plan {
    serde_json::from_value(json).unwrap()
}

/// The repository's Insights runtime, run through `uv` as a local runtime.
#[cfg(unix)]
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

#[cfg(unix)]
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
    Box::pin(asked(&configuration, &base, &node)).await;
    Box::pin(grouped(&configuration, &base, &service)).await;
    Box::pin(searched(&configuration, &base)).await;
    logged(&configuration, began).await;
    service.cleanup().await;
}

fn agent() -> Asked {
    Asked {
        surface: Surface::Agent,
        kept_at: None,
    }
}

fn model(base: &str) -> Reader {
    Reader::Model(questions::Model {
        base_url: base.to_owned(),
        token: "fixture-key".into(),
        model: "fixture/model".into(),
        strong: "fixture/model".into(),
        reasoning: mash_app::config::Reasoning::default(),
    })
}

fn request(question: &str, plan: Option<Plan>) -> Request {
    Request {
        question: question.into(),
        nodes: None,
        scope: QueryScope::default(),
        time_zone: Some("Europe/Berlin".into()),
        plan,
        approved: None,
    }
}

/// An agent's plan, the model's answer and plan, and saved questions.
#[expect(clippy::too_many_lines, reason = "one path up the ladder, in order")]
async fn asked(configuration: &mash_app::config::ResolvedConfig, base: &str, node: &str) {
    let found = questions::answer(
        configuration,
        request(
            "What did I work on, and how long did it take?",
            Some(steps(&json!([
                {"id": "saved", "need": "saved notes", "method": {"kind": "memory", "words": ["fixture"]}},
                {"id": "goals", "need": "what each chat set out to do", "method": {"kind": "facts", "facet": "goal", "words": []}},
                {"id": "topics", "need": "what the chats were about", "method": {"kind": "tally", "facet": "topic", "words": []}},
                {"id": "notes", "need": "what each chapter did", "method": {"kind": "notes", "note": "sentence", "words": ["fixture"], "chats_from": "goals"}},
                {"id": "time", "need": "active time", "proxy": "time between a session's first and last message", "method": {"kind": "measure", "grain": null, "measures": ["sessions", "active_minutes"], "aggregates": [], "group_by": ["agent"], "per": null, "filters": [], "limit": 5}},
                {"id": "chats", "need": "chats with goals and notes", "method": {"kind": "filter_chats", "of": ["goals", "notes"], "keep": "all", "limit": 10}},
                {"id": "kinds", "need": "the kinds of work", "method": {"kind": "group_and_name", "of": "notes"}},
                {"id": "claims", "need": "the answer", "method": {"kind": "extract", "of": ["goals", "kinds"], "focus": "what was worked on"}},
                {"id": "outside", "need": "work outside the chats", "method": {"kind": "unrecorded", "what": "meetings"}}
            ]))),
        ),
        &Reader::Caller,
        agent(),
    )
    .await
    .unwrap();
    let step = |id: &str| found.steps.iter().find(|step| step.id == id).unwrap();
    for id in ["goals", "topics", "notes", "time", "chats", "kinds"] {
        assert_eq!(
            step(id).state,
            StepState::Done,
            "{id}: {:?}",
            step(id).reason
        );
    }
    assert_eq!(step("claims").state, StepState::Yours);
    let goal = &step("goals").items[0];
    assert_eq!(goal.chat_id.as_deref(), Some("thread"));
    assert!(goal.message_id.is_some() && goal.node.as_deref() == Some(node));
    assert_eq!(
        step("topics").figures.len(),
        2,
        "{:?}",
        step("topics").figures
    );
    assert_ne!(step("chats").items.len(), 0);
    assert!(
        step("time")
            .figures
            .iter()
            .any(|figure| figure.unit == "minutes")
    );
    assert_eq!(found.unrecorded, ["meetings"]);
    assert_eq!(
        found.header.coverage.as_deref(),
        Some("Notes cover 1 of 1 chat")
    );
    assert!(found.parts.is_empty() && found.source_revision.is_some());
    assert!(
        found
            .header
            .pieces
            .iter()
            .any(|piece| piece.rung == 1 && piece.proxy)
    );

    // The model extracts claims and the reduce combines only those.
    let written = questions::answer(
        configuration,
        request(
            "How long did the fixture work take?",
            Some(steps(&json!([
                {"id": "time", "need": "active time", "method": {"kind": "measure", "grain": null, "measures": ["active_minutes"], "aggregates": [], "group_by": [], "per": null, "filters": [], "limit": 1}},
                {"id": "goals", "need": "the goal", "method": {"kind": "facts", "facet": "goal", "words": []}},
                {"id": "claims", "need": "what was done", "method": {"kind": "extract", "of": ["goals"], "focus": "the work done"}}
            ]))),
        ),
        &model(base),
        agent(),
    )
    .await
    .unwrap();
    assert_eq!(written.parts.len(), 1, "{:?}", written.parts);
    assert_eq!(
        written.parts[0].citations[0].chat_id.as_deref(),
        Some("thread")
    );
    assert_eq!(written.spend.requests, 2);
    assert!(written.header.cost.is_some());
    // Priced before anything was sent, and within its estimate.
    let estimate = written.estimate.as_ref().expect("an estimate");
    assert!(estimate.likely_tokens > 0 && estimate.max_tokens >= estimate.likely_tokens);
    assert_eq!(estimate.planning_tokens, 0, "the agent wrote the plan");
    assert!(
        written
            .header
            .estimate
            .as_deref()
            .is_some_and(|line| line.starts_with("Estimated ")),
        "{:?}",
        written.header
    );
    assert!(!written.spend.over_estimate);

    // Without a plan, the configured model writes one, checked like any other.
    let question = "What did I set out to do?";
    let drafted = questions::answer(
        configuration,
        request(question, None),
        &model(base),
        agent(),
    )
    .await
    .unwrap();
    assert_eq!(drafted.plan, plan(planned()));
    assert_eq!(drafted.spend.requests, 3);
    assert!(drafted.estimate.as_ref().unwrap().planning_tokens > 0);
    assert!(drafted.header.saved.is_none());

    // Saved, it runs as a method with its slots filled and says so; the
    // planner is not asked. Another question is not that saved one.
    let saved = questions::saved::save(
        configuration,
        question,
        &drafted.plan,
        questions::saved::SavedBy::Person,
    )
    .await
    .unwrap();
    let again = questions::answer(
        configuration,
        request("what did I set out to do", None),
        &model(base),
        agent(),
    )
    .await
    .unwrap();
    let matched = again.header.saved.clone().expect("the saved question");
    assert_eq!(
        (matched.id.as_str(), matched.phrasing.as_str()),
        (saved.id.as_str(), question)
    );
    assert!(again.header.pieces[0].label.starts_with("Saved method ("));
    assert_eq!(again.spend.requests, 2, "no plan is written");
    let other = questions::answer(
        configuration,
        request("What did I set out to do in December?", None),
        &model(base),
        agent(),
    )
    .await
    .unwrap();
    assert!(other.header.saved.is_none());
}

/// Topics placed in a hierarchy: the chat's two phrases in two base topics
/// under one broad topic, as a rebuild would leave them.
async fn plant_topics(service: &mash_server::test_support::Service) {
    use mash_app::topic_history::{HierarchyRow, NewPhrase, PhraseKey, TopicKind, TopicRow};
    let (group, node) = (&service.identity.group_id, &service.identity.node_id);
    let history = service.store.history();
    let key = |phrase: &str| PhraseKey {
        node_id: node.clone(),
        chat_id: "thread".into(),
        phrase: phrase.into(),
    };
    let phrases = [
        (key("fixture parser repair"), "a000000000000001"),
        (key("fixture documentation work"), "a000000000000002"),
    ];
    let added: Vec<NewPhrase> = phrases
        .iter()
        .map(|(key, _)| NewPhrase {
            key: key.clone(),
            vector: vec![1.0, 0.0],
            placed: None,
        })
        .collect();
    history
        .sync_topic_phrases(group, TopicKind::Topic, "fixture", &[], &added)
        .await
        .unwrap();
    let topic = |id: &str, level: i16, parent: Option<&str>, title: &str| TopicRow {
        id: id.into(),
        level,
        parent_id: parent.map(str::to_owned),
        title: Some(title.into()),
        description: Some(format!("Chats about {}.", title.to_lowercase())),
        centroid: vec![1.0, 0.0],
        named_from: Vec::new(),
        written_at: 1,
    };
    let topics = [
        topic(
            "a000000000000001",
            0,
            Some("b000000000000001"),
            "Fixture parsing",
        ),
        topic(
            "a000000000000002",
            0,
            Some("b000000000000001"),
            "Fixture documentation",
        ),
        topic("b000000000000001", 1, None, "Fixture work"),
    ];
    let hierarchy = HierarchyRow {
        version: 1,
        recipe: "fixture".into(),
        parameters: "0".repeat(64),
        prompt_digest: "0".repeat(64),
        model: "fixture/model".into(),
        run_id: None,
        built_at: 1,
        built_phrases: 2,
        input_tokens: 0,
        output_tokens: 0,
    };
    let placements: Vec<(PhraseKey, String, f32)> = phrases
        .iter()
        .map(|(key, topic)| (key.clone(), (*topic).to_owned(), 0.9))
        .collect();
    history
        .replace_topics(group, TopicKind::Topic, &hierarchy, &topics, &placements)
        .await
        .unwrap();
}

/// Once the history has a topic hierarchy, the topics step counts its
/// topics at every level, tallies count a phrase under its topic, and a
/// chapter search is seeded by the matched topics' chats.
async fn grouped(
    configuration: &mash_app::config::ResolvedConfig,
    base: &str,
    service: &mash_server::test_support::Service,
) {
    plant_topics(service).await;
    let found = questions::answer(
        configuration,
        request(
            "What were my chats about?",
            Some(steps(&json!([
                {"id": "parsing", "need": "parsing topics", "method": {"kind": "topics", "words": ["parser"]}},
                {"id": "broad", "need": "the broad topics", "method": {"kind": "topics", "words": []}},
                {"id": "tally", "need": "chats by topic", "method": {"kind": "tally", "facet": "topic", "words": []}}
            ]))),
        ),
        &Reader::Caller,
        agent(),
    )
    .await
    .unwrap();
    let step = |id: &str| found.steps.iter().find(|step| step.id == id).unwrap();
    let labels = |id: &str| {
        step(id)
            .figures
            .iter()
            .map(|figure| (figure.label.clone(), figure.value))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels("parsing"),
        [("chats about Fixture parsing".to_owned(), 1.0)]
    );
    assert!(
        step("parsing")
            .items
            .iter()
            .all(|item| item.value.as_deref() == Some("Fixture parsing")
                && item.message_id.is_some()),
        "{:?}",
        step("parsing").items
    );
    assert_ne!(step("parsing").items.len(), 0);
    assert_eq!(
        labels("broad"),
        [("chats about Fixture work".to_owned(), 1.0)]
    );
    // Two phrases, each counted under its own base topic's name.
    let mut tallied = labels("tally");
    tallied.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        tallied,
        [
            ("chats with topic fixture documentation".to_owned(), 1.0),
            ("chats with topic fixture parsing".to_owned(), 1.0),
        ]
    );
    assert_eq!(step("tally").items.len(), 2, "{:?}", step("tally").items);

    let waiting = questions::answer(
        configuration,
        request(
            "When did I repair the parser?",
            Some(steps(&json!([
                {"id": "found", "need": "the chapter", "method": {"kind": "read_search", "words": ["parser"], "facets": [], "chats_from": null, "focus": "the parser repair", "sample": false}}
            ]))),
        ),
        &model(base),
        agent(),
    )
    .await
    .unwrap();
    let budget = waiting.pending.expect("a budget");
    assert!(
        budget.seeds.iter().any(|seed| seed == "topics"),
        "{budget:?}"
    );
}

/// Reading chats: a pinned read and a budgeted search, each waiting for the
/// person's approval of a budget first.
async fn searched(configuration: &mash_app::config::ResolvedConfig, base: &str) {
    for method in [
        json!({"kind": "read_chats", "chats_from": "goals", "chats": 1}),
        json!({"kind": "read_search", "words": ["fixture"], "facets": ["choice"], "chats_from": null, "focus": "what was asked for", "sample": false}),
    ] {
        let reading = || {
            request(
                "What exactly did I ask for in the fixture chat?",
                Some(steps(&json!([
                    {"id": "goals", "need": "the chat", "method": {"kind": "facts", "facet": "goal", "words": []}},
                    {"id": "lines", "need": "the person's own words", "method": method.clone()}
                ]))),
            )
        };
        let waiting = questions::answer(configuration, reading(), &model(base), agent())
            .await
            .unwrap();
        let budget = waiting.pending.clone().expect("a budget");
        assert!(
            budget.candidates >= 1 && budget.max_tokens > 0,
            "{budget:?}"
        );
        assert!(waiting.parts.is_empty() && waiting.spend.requests == 0);
        let read = questions::answer(
            configuration,
            Request {
                approved: Some(budget.token.clone()),
                ..reading()
            },
            &model(base),
            agent(),
        )
        .await
        .unwrap();
        assert!(read.pending.is_none(), "{method}");
        let found = &read.steps[1];
        let report = found.search.as_ref().expect("a search report");
        assert!(report.read >= 1, "{report:?}");
        assert!(found.items.iter().any(|item| item.kind == "claim"));
        assert_eq!(read.parts.len(), 1);
        // A token for another budget is no approval.
        let refused = questions::answer(
            configuration,
            Request {
                approved: Some("0".repeat(64)),
                ..reading()
            },
            &model(base),
            agent(),
        )
        .await
        .unwrap();
        assert!(refused.pending.is_some());
    }
}

/// Every question is in the usage log by its shape, never its words; a
/// shape asked again is recurring; and "wrong" keeps the question.
async fn logged(configuration: &mash_app::config::ResolvedConfig, began: Instant) {
    let rows = loop {
        let rows = mash_app::core::insights::run(
            configuration,
            mash_app::core::insights::Request::Query(Box::new(mash_app::core::insights::Query {
                nodes: None,
                selection: None,
                sql: "SELECT query, parameters FROM usage WHERE operation = 'question'".into(),
                parameters: std::collections::BTreeMap::default(),
                limits: mash_app::core::insights::Limits::default(),
                chart: None,
            })),
        )
        .await
        .unwrap();
        let mash_app::core::insights::Response::Query(rows) = rows else {
            panic!("rows");
        };
        if rows.rows.len() >= 9 {
            break rows;
        }
        assert!(
            began.elapsed() < Duration::from_secs(240),
            "questions were not logged"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let text = serde_json::to_string(&rows.rows).unwrap();
    assert!(
        text.contains("read_search") && text.contains("waiting") && text.contains("shape"),
        "{text}"
    );
    assert!(
        !text.contains("fixture chat"),
        "a question's words are not logged"
    );
    let recurring = questions::shapes::recurring(configuration).await.unwrap();
    assert!(
        recurring
            .iter()
            .any(|shape| shape.methods.contains(&"read_search".to_owned()))
    );
    let plan = steps(
        &json!([{"id": "goals", "need": "x", "method": {"kind": "facts", "facet": "goal", "words": []}}]),
    );
    questions::shapes::wrong(
        configuration,
        "Which goals did I have?",
        &plan,
        Some("missed one".into()),
        Surface::Report,
    )
    .await
    .unwrap();
}
