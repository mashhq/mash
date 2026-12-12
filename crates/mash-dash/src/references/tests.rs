//! The two reference reads against a made-up service: what is asked for,
//! and that keys are masked and titles cut on the way back.
use super::{ReferenceParams, ReferencesParams, read_chat, read_touched};
use crate::{Dash, core};
use axum::{Json, Router, routing::post};
use mash_model::references::Kind;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const CREDENTIAL: &str = "AKIAIOSFODNN7EXAMPLE";

struct Fixture {
    state: Dash,
    asked: Arc<Mutex<Vec<(String, Value)>>>,
    _directory: tempfile::TempDir,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn reference(key: &str) -> Value {
    json!({"message_id": "m1", "kind": "file", "repository": "github.com/example/atlas",
           "key": key, "relation": "edited"})
}

async fn fixture() -> Fixture {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (one, many) = (asked.clone(), asked.clone());
    let service = Router::new()
        .route(
            "/v1/references",
            post(move |Json(body): Json<Value>| {
                one.lock()
                    .unwrap()
                    .push(("references".into(), body.clone()));
                async move {
                    Json(json!({"chat_id": body["chat_id"], "references": [
                        reference("src/reads.rs"), reference(&format!("keys/{CREDENTIAL}.txt"))
                    ]}))
                }
            }),
        )
        .route(
            "/v1/chats",
            post(move |Json(body): Json<Value>| {
                many.lock().unwrap().push(("chats".into(), body));
                async move {
                    Json(json!({"next_offset": null, "chats": [{
                        "chat_id": "chat", "provider": "codex", "node_id": "laptop",
                        "title": "First line of the prompt\nand everything after it",
                        "references": [reference("src/reads.rs")]
                    }]}))
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "version = 1\n[providers]\n[server]\ngroup_id='fixture'\nnode_id='home'\napi_url='http://{address}'\ntoken_env='HOME'\n"
        ),
    )
    .unwrap();
    let paths = core::Paths {
        config: Some(config),
        models_dir: None,
    };
    let state = Dash {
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
    };
    Fixture {
        state,
        asked,
        _directory: directory,
        task,
    }
}

#[tokio::test]
async fn a_chats_references_are_read_from_its_machine_and_masked() {
    let fixture = fixture().await;
    let params = ReferencesParams {
        id: "chat".into(),
        node: String::new(),
    };
    let found = read_chat(&fixture.state, params).await.unwrap();
    let asked = fixture.asked.lock().unwrap().clone();
    // No machine named reads this machine's chat.
    assert_eq!(asked[0].1, json!({"node_id": "home", "chat_id": "chat"}));
    assert_eq!(found.references[0].key, "src/reads.rs");
    assert!(!found.references[1].key.contains(CREDENTIAL));
}

#[tokio::test]
async fn a_references_chats_are_listed_oldest_first_with_titles_cut() {
    let fixture = fixture().await;
    let params = ReferenceParams {
        kind: Kind::File,
        key: "reads.rs".into(),
        offset: 0,
    };
    let page = read_touched(&fixture.state, params).await.unwrap();
    let asked = fixture.asked.lock().unwrap().clone();
    let (route, body) = &asked[0];
    assert_eq!(route, "chats");
    assert_eq!(body["reference_kind"], "file");
    assert_eq!(body["reference_key"], "reads.rs");
    assert_eq!(body["sort"], "created_at");
    assert_eq!(body["direction"], "asc");
    assert_eq!(
        page.chats[0].metadata.title.as_deref(),
        Some("First line of the prompt")
    );
    assert_eq!(page.chats[0].references.len(), 1);
}
