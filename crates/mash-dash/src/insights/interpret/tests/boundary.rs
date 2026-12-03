use super::super::{
    run,
    types::{Filters, Kind, Request},
};
use crate::{Dash, core};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy)]
enum ReplyMode {
    Success,
    Fail,
    Stale,
}

struct Fixture {
    state: Arc<Dash>,
    _directory: tempfile::TempDir,
    task: tokio::task::JoinHandle<()>,
    calls: Arc<AtomicUsize>,
    observed: Arc<Mutex<Option<Value>>>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn fixture(mode: ReplyMode, enabled: bool) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("index.sqlite3");
    let mut storage = crate::storage::Storage::open_writer(&database).unwrap();
    storage.commit_writer().unwrap();
    drop(storage);
    let connection = rusqlite::Connection::open(&database).unwrap();
    crate::storage::packed::register(&connection).unwrap();
    connection
        .execute_batch(
            "INSERT INTO chats(id,provider,title) VALUES('chat','codex','Naming');
             INSERT INTO messages(id,chat_id,ordinal,role,content_packed) VALUES
             ('user','chat',0,'user','Please use descriptive names.'),
             ('tool','chat',1,'tool','private raw tool data'),
             ('again','chat',2,'user','Please use descriptive names again.');",
        )
        .unwrap();
    drop(connection);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::new(Mutex::new(None));
    let count = calls.clone();
    let capture = observed.clone();
    let changed_database = database.clone();
    let service = axum::Router::new().route(
        "/chat/completions",
        axum::routing::post(
            move |headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>| {
                assert!(headers.contains_key("authorization"));
                count.fetch_add(1, Ordering::SeqCst);
                *capture.lock().unwrap() = Some(body.clone());
                let response = model_reply(&body);
                let database = changed_database.clone();
                async move {
                    if matches!(mode, ReplyMode::Stale) {
                        rusqlite::Connection::open(database)
                            .unwrap()
                            .execute("UPDATE silver_state SET revision=revision+1", [])
                            .unwrap();
                    }
                    if matches!(mode, ReplyMode::Fail) {
                        return (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            axum::Json(json!({"error":"fixture failure"})),
                        );
                    }
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(json!({"choices":[{
                            "message":{"content":response.to_string()},"finish_reason":"stop"
                        }]})),
                    )
                }
            },
        ),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, service).await.unwrap();
    });
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "version = 1\n[providers]\n[assistant]\nbase_url = 'http://{address}'\n\
             token_env = 'PATH'\nmodel = 'fixture/model'\nenabled = {enabled}\n"
        ),
    )
    .unwrap();
    let paths = core::Paths {
        config: Some(config),
        db: Some(database),
        models_dir: None,
    };
    let state = Dash {
        console: crate::mcp::console::Console::new(paths.clone()),
        paths,
        hosts: crate::allowed_hosts(address),
        loopback: true,
        access: crate::access::Access::new(None),
        shared_only: false,
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
        services: crate::services::Services::load(None).unwrap(),
        live: crate::live::Live::new(None, None),
        questions: Arc::new(tokio::sync::Semaphore::new(2)),
    };
    Fixture {
        state: Arc::new(state),
        _directory: directory,
        task,
        calls,
        observed,
    }
}

fn model_reply(body: &Value) -> Value {
    let input: Value =
        serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
    if input["kind"] == "sql" {
        return json!({"sql":"SELECT count(*) FROM chats","groups":[]});
    }
    let evidence: Vec<_> = input["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| {
            json!({
                "source_id":message["source_id"],"chat_id":message["chat_id"],
                "message_id":message["message_id"],"quote":"descriptive names"
            })
        })
        .collect();
    json!({"sql":null,"groups":[{
        "title":"Names","summary":"Descriptive names were requested.",
        "evidence":evidence,"measurements":[]
    }]})
}

fn request() -> Request {
    Request {
        scope: core::insights::Scope::Local,
        kind: Kind::RepeatedInstructions,
        question: "What did I repeat?".into(),
        filters: Filters::default(),
        consent: true,
    }
}

#[tokio::test]
async fn interpretation_boundary_calls_model_once_with_selected_dialogue() {
    let fixture = fixture(ReplyMode::Success, true).await;
    let result = run(&fixture.state, request()).await.unwrap();
    assert_eq!(result.groups.len(), 1);
    assert_eq!(result.analyzed_messages, 2);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    let observed = fixture.observed.lock().unwrap();
    let body = observed.as_ref().unwrap();
    assert_eq!(body["stream"], false);
    assert!(!body.to_string().contains("private raw tool data"));
    assert!(body.get("tools").is_none());
}

#[tokio::test]
async fn interpretation_boundary_requires_consent_and_enabled_model() {
    let active = fixture(ReplyMode::Success, true).await;
    let mut denied = request();
    denied.consent = false;
    assert!(run(&active.state, denied).await.is_err());
    assert_eq!(active.calls.load(Ordering::SeqCst), 0);
    drop(active);
    let disabled = fixture(ReplyMode::Success, false).await;
    assert!(run(&disabled.state, request()).await.is_err());
    assert_eq!(disabled.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn interpretation_boundary_never_retries_model_failure() {
    let fixture = fixture(ReplyMode::Fail, true).await;
    assert!(run(&fixture.state, request()).await.is_err());
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn interpretation_boundary_rejects_changed_source_before_returning() {
    let fixture = fixture(ReplyMode::Stale, true).await;
    let error = run(&fixture.state, request()).await.unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::SourceChanged);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn interpretation_boundary_drafts_sql_using_schema_without_history() {
    use std::{io::Write, os::unix::fs::PermissionsExt};
    let fixture = fixture(ReplyMode::Success, true).await;
    let executable = fixture
        .state
        .paths
        .config
        .as_ref()
        .unwrap()
        .with_file_name("schema-engine");
    std::fs::write(
        &executable,
        "#!/bin/sh\ncat >/dev/null\nprintf '%s' \
         '{\"ok\":true,\"result\":{\"format_version\":1,\"tables\":[\
         {\"name\":\"chats\",\"description\":\"Canonical chats\",\"columns\":[\
         {\"name\":\"id\",\"type\":\"VARCHAR\"}]}]}}'\n",
    )
    .unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut config = std::fs::OpenOptions::new()
        .append(true)
        .open(fixture.state.paths.config.as_ref().unwrap())
        .unwrap();
    writeln!(
        config,
        "[analytics]\nexecutable = '{}'",
        executable.display()
    )
    .unwrap();
    drop(config);
    let mut input = request();
    input.kind = Kind::Sql;
    input.question = "How many chats do I have?".into();
    let result = run(&fixture.state, input).await.unwrap();
    assert_eq!(result.sql.as_deref(), Some("SELECT count(*) FROM chats"));
    assert!(result.groups.is_empty());
    assert_eq!(result.analyzed_messages, 0);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    let observed = fixture.observed.lock().unwrap();
    let input: Value = serde_json::from_str(
        observed.as_ref().unwrap()["messages"][1]["content"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(input["messages"], json!([]));
    assert_eq!(input["schema"]["tables"][0]["name"], "chats");
    assert!(!input.to_string().contains("descriptive names"));
}

#[tokio::test]
async fn interpretation_router_enforces_auth_origin_and_reaches_the_model() {
    let mut fixture = fixture(ReplyMode::Success, true).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let state = Arc::get_mut(&mut fixture.state).unwrap();
    state.hosts = crate::allowed_hosts(address);
    state.loopback = false;
    state.access = crate::access::Access::new(Some(token));
    let router = crate::router(fixture.state.clone());
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let client = reqwest::Client::new();
    let url = format!("http://{address}/api/insights/interpret");
    let body = json!({
        "kind":"repeated_instructions","question":"What did I repeat?","consent":true
    });
    let stranger = client.post(&url).json(&body).send().await.unwrap();
    assert_eq!(stranger.status(), reqwest::StatusCode::UNAUTHORIZED);
    let foreign = client
        .post(&url)
        .bearer_auth(token)
        .header("Origin", "https://attacker.invalid")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), reqwest::StatusCode::FORBIDDEN);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
    let response = client
        .post(&url)
        .bearer_auth(token)
        .header("Origin", format!("http://{address}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let result: Value = response.json().await.unwrap();
    assert_eq!(result["analyzed_messages"], 2);
    assert_eq!(result["groups"][0]["evidence"].as_array().unwrap().len(), 2);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    task.abort();
}
