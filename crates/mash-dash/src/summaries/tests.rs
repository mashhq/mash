//! Summarize against a made-up history service and a made-up model: what is
//! sent, the one correction, and that only what passes is kept.
use super::{summarize, writing};
use crate::{Dash, core};
use axum::{Json, Router, routing::post};
use mash_app::shared::protocol::chapters::{
    Chapter, ChapterBasis, ChapterBoundary, ChapterNames, ChapterUnit, ChatChapters,
};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

const CREDENTIAL: &str = "AKIAIOSFODNN7EXAMPLE";

#[derive(Clone, Copy)]
enum Mode {
    /// The model names every chapter it is asked to, well.
    Writes,
    /// The first reply invents a chapter and leaves two out; the correction is right.
    WrongOnce,
    /// Every reply is wrong.
    Wrong,
    /// The model service fails.
    Fails,
}

struct Fixture {
    state: Arc<Dash>,
    _directory: tempfile::TempDir,
    task: tokio::task::JoinHandle<()>,
    calls: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<Value>>>,
    kept: Arc<Mutex<Option<ChapterNames>>>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn chapter(first: i64, last: i64) -> Chapter {
    Chapter {
        message_id: format!("m{first}"),
        first_ordinal: first,
        last_ordinal: last,
        messages: u64::try_from(last - first + 1).unwrap(),
        turns: Some(2),
        started_at: None,
        boundary: if first == 0 {
            ChapterBoundary::Start
        } else {
            ChapterBoundary::Shift
        },
        opening: Some(format!("request {first}")),
        title: None,
        description: None,
    }
}

/// The chat's chapters now: three of four messages each.
fn outline() -> Vec<Chapter> {
    vec![chapter(0, 3), chapter(4, 7), chapter(8, 11)]
}

/// Each chapter starts with a request, then a tool call, a tool result and a reply.
fn messages(offset: i64, limit: i64) -> Vec<Value> {
    (offset..(offset + limit).min(12))
        .map(|ordinal| match ordinal % 4 {
            0 => json!({"id": format!("m{ordinal}"), "ordinal": ordinal, "role": "user",
                        "content": format!("please do task {ordinal} with key {CREDENTIAL}"), "created_at": null}),
            1 => json!({"id": format!("m{ordinal}"), "ordinal": ordinal, "role": "assistant",
                        "content": "", "created_at": null,
                        "tools": {"tool_calls": [{"call_id": "c", "name": "Bash", "input": {"command": "secret-tool-input"}}]}}),
            2 => json!({"id": format!("m{ordinal}"), "ordinal": ordinal, "role": "tool",
                        "content": "TOOL OUTPUT NOT FOR THE MODEL", "created_at": null}),
            _ => json!({"id": format!("m{ordinal}"), "ordinal": ordinal, "role": "assistant",
                        "content": format!("Done with task {}.", ordinal - 3), "created_at": null}),
        })
        .collect()
}

/// The chapters the service serves: the names kept for them on top.
fn served(kept: Option<&ChapterNames>) -> ChatChapters {
    let mut chapters = outline();
    let mut summary = None;
    if let Some(kept) = kept {
        for (chapter, name) in chapters.iter_mut().zip(&kept.chapters) {
            if name.names(chapter) {
                chapter.title = Some(name.title.clone());
                chapter.description = Some(name.description.clone());
            }
        }
        if chapters.iter().zip(&kept.chapters).all(|(c, n)| n.names(c)) {
            summary = Some(kept.summary.clone());
        }
    }
    ChatChapters {
        chat_id: "chat".into(),
        unit: ChapterUnit::Turns,
        basis: ChapterBasis::Similarity,
        notice: None,
        summary,
        chapters,
    }
}

fn history(kept: Arc<Mutex<Option<ChapterNames>>>) -> Router {
    let names = kept.clone();
    Router::new()
        .route(
            "/v1/chapters",
            post(move || {
                let kept = kept.clone();
                async move { Json(served(kept.lock().unwrap().as_ref())) }
            }),
        )
        .route(
            "/v1/chapters/names",
            post(move |Json(request): Json<ChapterNames>| {
                let kept = names.clone();
                async move {
                    let answer = served(Some(&request));
                    *kept.lock().unwrap() = Some(request);
                    Json(answer)
                }
            }),
        )
        .route(
            "/v1/chat",
            post(|Json(request): Json<Value>| async move {
                let offset = request["offset"].as_i64().unwrap();
                let limit = request["limit"].as_i64().unwrap();
                Json(json!({"chat": null, "messages": messages(offset, limit)}))
            }),
        )
}

/// A good reply naming the chapters `numbers`.
fn good(numbers: &[usize]) -> String {
    let chapters: Vec<Value> = numbers
        .iter()
        .map(|n| json!({"n": n, "title": format!("Working on task {n}"), "description": format!("Asked for task {n} and finished it.")}))
        .collect();
    json!({"summary": "The person worked through three tasks with their agent and finished each one.", "chapters": chapters}).to_string()
}

fn model(mode: Mode, calls: Arc<AtomicUsize>, asked: Arc<Mutex<Vec<Value>>>) -> Router {
    Router::new().route(
        "/chat/completions",
        post(move |headers: axum::http::HeaderMap, Json(body): Json<Value>| {
            let calls = calls.clone();
            let asked = asked.clone();
            async move {
                // Only the machine's credential reaches the service's gateway.
                assert_eq!(headers["authorization"], crate::tests::service::credential());
                let call = calls.fetch_add(1, Ordering::SeqCst);
                let input: Value =
                    serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
                asked.lock().unwrap().push(body);
                let wanted: Vec<usize> = input["chapters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|chapter| chapter["title"].is_null())
                    .map(|chapter| usize::try_from(chapter["n"].as_u64().unwrap()).unwrap())
                    .collect();
                let content = match mode {
                    Mode::Fails => {
                        return (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(json!({})));
                    }
                    Mode::Writes => good(&wanted),
                    Mode::WrongOnce if call > 0 => format!("```json\n{}\n```", good(&wanted)),
                    Mode::WrongOnce | Mode::Wrong => json!({
                        "summary": "Short.",
                        "chapters": [{"n": 1, "title": "**Setup**", "description": "Set things up for the work."},
                                     {"n": 9, "title": "Invented", "description": "A chapter that is not there."}]
                    })
                    .to_string(),
                };
                (
                    axum::http::StatusCode::OK,
                    Json(json!({"choices":[{"message":{"content":content},"finish_reason":"stop"}]})),
                )
            }
        }),
    )
}

async fn fixture(mode: Mode, enabled: bool) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::new(Mutex::new(None));
    let offered =
        crate::tests::service::offered("fixture/chat", Some("fixture/model"), 24_000, None);
    let service =
        crate::tests::service::gateway(offered, model(mode, calls.clone(), asked.clone()))
            .merge(history(kept.clone()));
    let task = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "version = 1\n[providers]\n[server]\ngroup_id='fixture'\nnode_id='home'\napi_url='http://{address}'\ntoken_env='HOME'\n\
             [assistant]\nbase_url = 'https://models.example.com/v1'\ntoken_env = 'MASH_TEST_API_TOKEN'\nmodel = 'fixture/chat'\nreflection_model = 'fixture/model'\nenabled = {enabled}\n"
        ),
    )
    .unwrap();
    let state = dash(core::Paths {
        config: Some(config),
        models_dir: None,
    });
    Fixture {
        state: Arc::new(state),
        _directory: directory,
        task,
        calls,
        asked,
        kept,
    }
}

/// A dashboard reading `paths`' configuration.
pub(super) fn dash(paths: core::Paths) -> Dash {
    Dash {
        console: crate::mcp::console::Console::new(paths.clone()),
        paths,
        hosts: Vec::new(),
        loopback: true,
        access: crate::access::Access::new(None),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
        services: crate::services::Services::load(None).unwrap(),
        live: crate::live::Live::new(None),
        questions: Arc::new(tokio::sync::Semaphore::new(2)),
        reflections: crate::insights::Writings::default(),
    }
}

#[tokio::test]
async fn summarize_sends_only_masked_dialogue_excerpts_and_keeps_what_passes() {
    let fixture = fixture(Mode::Writes, true).await;
    let found = summarize(&fixture.state, "chat".into(), Some("home".into()))
        .await
        .unwrap();
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        found.summary.as_deref(),
        Some("The person worked through three tasks with their agent and finished each one.")
    );
    let titles: Vec<_> = found
        .chapters
        .iter()
        .map(|chapter| chapter.title.clone().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Working on task 1",
            "Working on task 2",
            "Working on task 3"
        ]
    );
    let kept = fixture.kept.lock().unwrap().clone().unwrap();
    assert_eq!(kept.node_id, "home");
    assert_eq!(kept.chapters.len(), 3);
    assert_eq!(kept.chapters[2].last_ordinal, 11);
    let asked = fixture.asked.lock().unwrap();
    let body = asked[0].to_string();
    assert_eq!(asked[0]["model"], "fixture/model");
    assert!(asked[0].get("tools").is_none(), "no lookups are offered");
    assert!(body.contains("please do task 4"), "{body}");
    assert!(body.contains("Done with task 4."), "{body}");
    assert!(!body.contains(CREDENTIAL), "credentials are masked: {body}");
    assert!(
        !body.contains("TOOL OUTPUT"),
        "tool output is never sent: {body}"
    );
    assert!(
        !body.contains("secret-tool-input"),
        "tool calls are never sent: {body}"
    );
}

#[tokio::test]
async fn one_correction_names_the_failing_fields_and_its_answer_is_kept() {
    let fixture = fixture(Mode::WrongOnce, true).await;
    let found = summarize(&fixture.state, "chat".into(), None)
        .await
        .unwrap();
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 2);
    assert!(found.chapters.iter().all(|chapter| chapter.title.is_some()));
    let asked = fixture.asked.lock().unwrap();
    let correction = asked[1]["messages"][3]["content"].as_str().unwrap();
    for named in [
        "summary:",
        "chapters[1].title: write plain text",
        "n=9 is not a chapter to name",
        "name chapters 2, 3 too",
    ] {
        assert!(correction.contains(named), "{named}: {correction}");
    }
}

#[tokio::test]
async fn nothing_is_kept_when_the_correction_still_fails_or_the_service_does() {
    for (mode, calls) in [(Mode::Wrong, 2), (Mode::Fails, 1)] {
        let fixture = fixture(mode, true).await;
        let error = summarize(&fixture.state, "chat".into(), None)
            .await
            .unwrap_err();
        assert_eq!(fixture.calls.load(Ordering::SeqCst), calls, "never retried");
        assert!(fixture.kept.lock().unwrap().is_none(), "{error:?}");
    }
}

#[tokio::test]
async fn a_named_chat_is_not_sent_again_and_only_changed_chapters_are_named() {
    let fixture = fixture(Mode::Writes, true).await;
    summarize(&fixture.state, "chat".into(), None)
        .await
        .unwrap();
    summarize(&fixture.state, "chat".into(), None)
        .await
        .unwrap();
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1, "already named");

    // The last chapter grew: its old name no longer fits, the others do.
    {
        let mut kept = fixture.kept.lock().unwrap();
        let names = kept.as_mut().unwrap();
        names.chapters[2].last_ordinal = 10;
        names.chapters[0].title = "Kept title".into();
    }
    let found = summarize(&fixture.state, "chat".into(), None)
        .await
        .unwrap();
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 2);
    let input: Value = serde_json::from_str(
        fixture.asked.lock().unwrap()[1]["messages"][1]["content"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let given: Vec<Value> = input["chapters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|chapter| chapter["title"].clone())
        .collect();
    assert_eq!(
        given,
        [json!("Kept title"), json!("Working on task 2"), Value::Null]
    );
    assert_eq!(found.chapters[0].title.as_deref(), Some("Kept title"));
    assert_eq!(
        found.chapters[2].title.as_deref(),
        Some("Working on task 3")
    );
}

#[tokio::test]
async fn without_mashy_nothing_is_asked() {
    let fixture = fixture(Mode::Writes, false).await;
    assert!(
        summarize(&fixture.state, "chat".into(), None)
            .await
            .is_err()
    );
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn checks_refuse_invented_repeated_and_marked_up_names() {
    let found = served(None);
    let reply = |chapters: Value| {
        json!({"summary": "The person worked through three tasks and finished them all.", "chapters": chapters}).to_string()
    };
    let name = |n: usize, title: &str| json!({"n": n, "title": title, "description": "What happened in this part."});
    assert!(
        writing::check(
            &reply(json!([name(1, "One"), name(2, "Two"), name(3, "Three")])),
            &found
        )
        .is_ok()
    );
    let problems = writing::check(
        &reply(json!([
            name(1, "Same"),
            name(1, "Same again"),
            name(2, "same again"),
            name(4, "Extra")
        ])),
        &found,
    )
    .err()
    .unwrap();
    for named in [
        "chapter 1 is named twice",
        "n=4 is not a chapter to name",
        "name chapters 3 too",
        "chapters[2].title: repeats chapter 1's title",
    ] {
        assert!(problems.contains(named), "{named}: {problems}");
    }
    assert!(writing::check("Here is a summary!", &found).is_err());
}
