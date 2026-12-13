//! Normal entry-point regressions for service-owned history.
use super::{Operation, Paths, Request, Response, execute};
use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type Requests = Arc<Mutex<Vec<Value>>>;

pub(super) fn paths(root: &std::path::Path, address: std::net::SocketAddr) -> Paths {
    let config = root.join("config.toml");
    std::fs::write(
        &config,
        format!(
            "version=1\nproviders={{}}\n[server]\napi_url=\"http://{address}\"\ngroup_id=\"group\"\nnode_id=\"machine\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n"
        ),
    )
    .unwrap();
    Paths {
        config: Some(config),
        models_dir: Some(root.join("absent-models")),
    }
}

async fn window(State(requests): State<Requests>, Json(request): Json<Value>) -> Json<Value> {
    requests.lock().unwrap().push(request);
    Json(json!({
        "chat": {"chat_id":"chat", "message_count":12, "omitted_before":3, "omitted_after":8},
        "messages": [{"id":"message", "ordinal":3, "role":"user", "content":"hello", "created_at":null}]
    }))
}

#[tokio::test]
async fn service_core_reads_own_machine_and_preserves_chat_window() {
    let requests = Requests::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path(), listener.local_addr().unwrap());
    let app = Router::new()
        .route("/v1/view", post(window))
        .route("/v1/chat", post(window))
        .with_state(requests.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    for operation in [
        Operation::View {
            id: "message".into(),
            context: 2,
            node: None,
        },
        Operation::ChatMessages {
            chat_id: "chat".into(),
            offset: 3,
            limit: 1,
            node: Some("other-machine".into()),
        },
    ] {
        let Response::View(result) = execute(Request {
            paths: paths.clone(),
            operation,
        })
        .await
        .unwrap() else {
            panic!("expected transcript");
        };
        let chat = result.chat.unwrap();
        assert_eq!(
            (chat.message_count, chat.omitted_before, chat.omitted_after),
            (12, 3, 8)
        );
        assert_eq!(result.messages[0].id, "message");
        assert!(result.notice.is_some());
    }
    assert!(!root.path().join("ingestion").exists());
    let received = requests.lock().unwrap();
    assert_eq!(received[0]["node_id"], "machine");
    assert_eq!(received[1]["node_id"], "other-machine");
    server.abort();
}

#[tokio::test]
async fn service_core_sends_the_id_stored_in_the_local_call() {
    use crate::usage::{self, Started, Surface, Trace};
    let received = Arc::new(Mutex::new(Vec::<String>::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path(), listener.local_addr().unwrap());
    let captured = received.clone();
    let app = Router::new().route(
        "/v1/view",
        post(move |headers: axum::http::HeaderMap| {
            let captured = captured.clone();
            async move {
                captured.lock().unwrap().push(
                    headers[mash_model::caller::CALL_HEADER]
                        .to_str()
                        .unwrap()
                        .into(),
                );
                Json(json!({"chat":null,"messages":[{
                    "id":"message","ordinal":0,"role":"user","content":"fixture","created_at":null
                }]}))
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let trace = Trace::default();
    let started = Started::now();
    trace
        .scope(execute(Request {
            paths: paths.clone(),
            operation: Operation::View {
                id: "message".into(),
                context: 0,
                node: None,
            },
        }))
        .await
        .unwrap();
    let mut call = started.call(Surface::Mcp, "view", json!({}));
    call.traced(&trace);
    let expected = call.call_id.clone().unwrap();
    let configuration = paths.config.unwrap();
    usage::record(&configuration, call);
    assert!(usage::flush(std::time::Duration::from_secs(5)));
    let log = rusqlite::Connection::open(usage::path_for(&configuration)).unwrap();
    let stored: String = log
        .query_row("SELECT call_id FROM calls", [], |row| row.get(0))
        .unwrap();
    assert_eq!(stored, expected);
    assert_eq!(*received.lock().unwrap(), vec![expected]);
    server.abort();
}

#[tokio::test]
async fn service_core_outage_fails_reads_search_and_forget_without_local_state() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path(), listener.local_addr().unwrap());
    let app = Router::new().fallback(|| async { StatusCode::SERVICE_UNAVAILABLE });
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    for operation in [
        Operation::View {
            id: "message".into(),
            context: 2,
            node: None,
        },
        Operation::DashboardCatalog,
        Operation::Forget { id: "chat".into() },
        Operation::LiveSearch {
            query: "hello".into(),
            limit: None,
            filters: Box::default(),
        },
    ] {
        assert!(
            execute(Request {
                paths: paths.clone(),
                operation
            })
            .await
            .is_err()
        );
    }
    assert!(!root.path().join("ingestion").exists());
    server.abort();
}

#[tokio::test]
async fn service_core_requires_explicit_service_configuration() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
    let error = execute(Request {
        paths: Paths {
            config: Some(config),
            ..Paths::default()
        },
        operation: Operation::DashboardCatalog,
    })
    .await
    .unwrap_err();
    assert!(error.error.message.contains("[server]"));
}

#[tokio::test]
async fn service_core_view_opens_a_chat_at_its_first_message() {
    async fn chat(Json(request): Json<Value>) -> Json<Value> {
        assert_eq!(request["node_id"], "other-machine");
        assert_eq!(request["limit"], 1);
        match request["chat_id"].as_str().unwrap() {
            "known" => Json(json!({
                "chat":{"chat_id":"known", "message_count":2, "omitted_before":0, "omitted_after":1},
                "messages":[{"id":"first-message", "ordinal":0, "role":"user", "content":"hello", "created_at":null}]
            })),
            "empty" => Json(json!({
                "chat":{"chat_id":"empty", "message_count":0, "omitted_before":0, "omitted_after":0},
                "messages":[]
            })),
            _ => Json(json!({"chat":null, "messages":[]})),
        }
    }
    // Only the chat's first message is a message ID here, and it reads with
    // the context the caller asked for.
    async fn view(Json(request): Json<Value>) -> Json<Value> {
        assert_eq!(request["node_id"], "other-machine");
        if request["id"] != "first-message" {
            return Json(json!({"chat":null, "messages":[]}));
        }
        assert_eq!(request["context"], 1);
        Json(json!({
            "chat":{"chat_id":"known", "message_count":2, "omitted_before":0, "omitted_after":0},
            "messages":[
                {"id":"first-message", "ordinal":0, "role":"user", "content":"hello", "created_at":null},
                {"id":"reply", "ordinal":1, "role":"assistant", "content":"hi", "created_at":null}
            ]
        }))
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path(), listener.local_addr().unwrap());
    let app = Router::new()
        .route("/v1/view", post(view))
        .route("/v1/chat", post(chat));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let read = |id: &str| {
        execute(Request {
            paths: paths.clone(),
            operation: Operation::View {
                id: id.into(),
                context: 1,
                node: Some("other-machine".into()),
            },
        })
    };
    let Response::View(opened) = read("known").await.unwrap() else {
        panic!("view answered with something else");
    };
    assert_eq!(opened.id, "known");
    let ids: Vec<&str> = opened
        .messages
        .iter()
        .map(|message| message.id.as_str())
        .collect();
    assert_eq!(ids, ["first-message", "reply"]);
    for (id, guidance) in [
        ("empty", "retains no messages"),
        ("unknown", "no message or chat with ID"),
    ] {
        let error = read(id).await.unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::NotFound);
        assert!(
            error.error.message.contains(guidance),
            "{}",
            error.error.message
        );
    }
    server.abort();
}

#[tokio::test]
async fn service_core_word_search_keeps_machine_identity_and_released_lookup() {
    async fn search(State(requests): State<Requests>, Json(request): Json<Value>) -> Json<Value> {
        requests.lock().unwrap().push(request);
        Json(json!({
            "lexical": [{"id":"message", "chat_id":"chat", "provider":"codex",
                "role":"user", "content":"hello world", "lexical_score":1.0,
                "fusion_score":1.0, "node_id":"machine"}],
            "semantic":[], "documents":[]
        }))
    }
    let requests = Requests::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path(), listener.local_addr().unwrap());
    let app = Router::new()
        .route("/v1/search", post(search))
        .with_state(requests.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let Response::Search(response) = execute(Request {
        paths: paths.clone(),
        operation: Operation::Search {
            query: "hello".into(),
            intent: Some(crate::views::exact::Intent::ExactMention),
            limit: Some(10),
            offset: 0,
            unit: Some(crate::search_results::SearchUnit::Messages),
            fusion: crate::views::config::FusionOverrides::default(),
            ranking: None,
            vector_search: None,
            diagnostics: true,
            filters: Box::default(),
        },
    })
    .await
    .unwrap() else {
        panic!("expected search");
    };
    let encoded = serde_json::to_value(response).unwrap();
    assert_eq!(encoded["results"][0]["node_id"], "machine");
    assert_eq!(encoded["results"][0]["lookup"]["view"]["shared"], "machine");
    assert_eq!(encoded["results"][0]["lookup"]["view"]["id"], "message");
    assert_eq!(
        encoded["diagnostics"]["completed_sources"],
        json!(["shared"])
    );
    let stages = encoded["diagnostics"]["stages"].as_array().unwrap();
    let retrieval = stages
        .iter()
        .find(|stage| stage["stage"] == "shared-candidates")
        .unwrap();
    assert_eq!(retrieval["calls"], 1);
    assert_eq!(retrieval["completed_calls"], 1);
    assert_eq!(retrieval["items_out"], 1);
    assert_eq!(retrieval["filters_before_limit"], true);
    assert_eq!(requests.lock().unwrap()[0]["exclude_self"], false);
    assert!(!root.path().join("ingestion").exists());
    server.abort();
}

/// Forgetting a chat or a memory removes the calls that named it from this
/// machine's usage log, and the forget's own row does not name it.
#[tokio::test]
async fn forgetting_removes_what_it_named_from_the_usage_log() {
    use crate::usage::{self, Returned, Started, Surface, Trace};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path(), listener.local_addr().unwrap());
    let app = Router::new()
        .route(
            "/v1/forget",
            post(|| async { Json(json!({"id": "gone", "forgotten": true, "revision": 2})) }),
        )
        .route(
            "/v1/records/mutate",
            post(|| async {
                Json(json!({"record_id": "record/a/1", "revision": 3, "related": null}))
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let configuration = paths.config.clone().unwrap();
    for (tool, response) in [
        ("search", json!({"results": [{"chat_id": "gone"}]})),
        ("list-records", json!({"records": [{"id": "record/a/1"}]})),
        ("search", json!({"results": [{"chat_id": "kept"}]})),
    ] {
        let mut call = Started::now().call(Surface::Cli, tool, json!({}));
        call.response = Some(Returned::Json(response));
        usage::record(&configuration, call);
    }
    assert!(usage::flush(std::time::Duration::from_secs(5)));
    let trace = Trace::default();
    let forget = execute(Request {
        paths: paths.clone(),
        operation: Operation::Forget { id: "gone".into() },
    });
    assert!(matches!(
        trace.scope(forget).await.unwrap(),
        Response::Forget(_)
    ));
    assert_eq!(trace.take().forgotten.as_deref(), Some("gone"));
    let mutation: crate::records::Mutation = serde_json::from_value(json!({
        "operation_id": "op",
        "change": {"action": "forget", "expected": {"id": "record/a/1", "revision": 2}}
    }))
    .unwrap();
    execute(Request {
        paths,
        operation: Operation::RecordMutation(mutation),
    })
    .await
    .unwrap();
    let log = rusqlite::Connection::open(usage::path_for(&configuration)).unwrap();
    let left: String = log
        .query_row("SELECT group_concat(tool) FROM calls", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, "search");
    let kept: String = log
        .query_row("SELECT id FROM call_results", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kept, "kept");
    server.abort();
}
