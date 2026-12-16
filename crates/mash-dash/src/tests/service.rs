//! Stand-in HTTP history service for dashboard boundary tests.
use axum::{
    Json, Router,
    response::IntoResponse,
    routing::{get, post},
};
use serde_json::{Value, json};

pub(crate) async fn serve(directory: &std::path::Path, routes: Router) -> crate::core::Paths {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    let config = directory.join("config.toml");
    std::fs::write(&config, format!(
        "version=1\nproviders={{}}\n[server]\ngroup_id='fixture'\nnode_id='local'\napi_url='http://{address}'\ntoken_env='HOME'\n"
    )).unwrap();
    crate::core::Paths {
        config: Some(config),
        ..Default::default()
    }
}

pub(crate) fn messages() -> Value {
    json!([{"id":"source","ordinal":0,"role":"user","content":"The fixture uses port 8080.","created_at":null}])
}

fn record() -> Value {
    json!({
        "node_id":"local","id":"fixture-record","owner":"fixture","scope":{"kind":"personal"},
        "current_revision":1,"conflicted":false,"links":[],"next_before_revision":null,"next_link_offset":null,
        "revisions":[{"revision":1,"recorded_at":1,"evidence_current":true,"confirmations":0,"confirmation_history":[],
            "body":{"statement":"Fixture uses port 8080","rationale":"Reported in chat","review":"established",
                "details":{"kind":"preference","state":"active","conditions":[]},"effective_at":null,"recorded_by":"HTTP test"},
            "evidence":[{"chat_id":"fixture","message_id":"source","fingerprint":"fixture","quote":"port 8080"}]}]
    })
}

async fn view(Json(input): Json<Value>) -> axum::response::Response {
    if input["node_id"] != "local" || input["id"] != "source" {
        return Json(json!({"chat":null,"messages":[]})).into_response();
    }
    Json(json!({"chat":{"chat_id":"fixture","message_count":1,"omitted_before":0,"omitted_after":0},"messages":messages()})).into_response()
}

async fn chat(Json(input): Json<Value>) -> axum::response::Response {
    if input["node_id"] != "local" || input["chat_id"] != "fixture" {
        return Json(json!({"chat":null,"messages":[]})).into_response();
    }
    Json(json!({"chat":{"chat_id":"fixture","message_count":1,"omitted_before":0,"omitted_after":0},"messages":messages()})).into_response()
}

async fn detail(Json(input): Json<Value>) -> axum::response::Response {
    if input["id"] != "fixture-record"
        || input["node_id"]
            .as_str()
            .is_some_and(|node| node != "local")
    {
        return (axum::http::StatusCode::NOT_FOUND, Json(json!({"error":{"kind":"not-found","message":"Memory not found","retryable":false}}))).into_response();
    }
    Json(record()).into_response()
}

pub(crate) fn routes() -> Router {
    Router::new()
        .route("/v1/freshness", get(|| async { Json(json!({"group_id":"fixture","nodes":[{
            "node_id":"local","instance":"fixture","revision":1,"chats":1,"messages":1,
            "lexical_current":true,"views_current":true,"last_synced_at":null,"last_updated_at":null
        }]})) }))
        .route("/v1/catalog", get(|| async { Json(json!([])) }))
        .route("/v1/view", post(view))
        .route("/v1/chat", post(chat))
        .route("/v1/records", post(|Json(input): Json<Value>| async move {
            assert_eq!(input["kind"], "preference");
            assert_eq!(input["chat"], "fixture");
            assert_eq!(input["ranked"], true);
            assert_eq!(input["chats"], json!(["first", "second"]));
            assert_eq!(input["limit"], 100);
            Json(json!({"records":[record()],"next_offset":null,"next_cursor":null}))
        }))
        .route("/v1/record", post(detail))
        .route("/v1/records/queue", post(|Json(input): Json<Value>| async move {
            let items = if input["count_only"] == true {
                json!([])
            } else {
                json!([{"reason":"unconfirmed","since":1,"records":[{"record":record(),"agent":"codex","valid_from":1}]}])
            };
            Json(json!({"items":items,"total":1,"queue_revision":"fixture"}))
        }))
        // The service's own guard: a revision the record has moved past is a
        // conflict, and a repeated operation answers as it did.
        .route("/v1/records/review", post(|Json(input): Json<Value>| async move {
            assert_eq!(input["via"], "dashboard");
            assert_eq!(input["record"]["node_id"], "local");
            assert!(input.get("evidence").is_none() && input.get("queue_revision").is_none());
            if input["record"]["revision"] != 1 {
                return (axum::http::StatusCode::CONFLICT, Json(json!({"error":{"kind":"conflict","message":"record revision changed; reread before reviewing","retryable":false}}))).into_response();
            }
            Json(json!({"record_id":input["record"]["id"],"revision":1,"related":null,"reused":false})).into_response()
        }))
        .route("/v1/projects", post(|| async { Json(projects()) }))
        .route("/v1/projects/change", post(|Json(input): Json<Value>| async move {
            assert_eq!(input["action"], "join");
            Json(json!({"project":{"key":"github.com/acme/atlas","name":"Atlas"},"changed":true}))
        }))
        // A confirm that names anything but the preview is a changed selection.
        .route("/v1/records/move", post(|Json(input): Json<Value>| async move {
            let confirm = input.get("confirm").and_then(Value::as_str);
            if confirm.is_some_and(|revision| revision != "preview-1") {
                return (axum::http::StatusCode::CONFLICT, Json(json!({"error":{"kind":"conflict","message":"the selection changed since the preview; nothing moved","retryable":false}}))).into_response();
            }
            Json(json!({"to":{"kind":"personal"},"records":[{"node_id":"local","id":"fixture-record","kind":"decision","scope":{"kind":"repository","identity":"github.com/acme/atlas"},"revision":1}],
                "decisions":1,"preferences":0,"notes":0,"elsewhere":0,"revision":"preview-1","moved":confirm.is_some()})).into_response()
        }))
}

/// What the stand-in service says of its model gateway: on for this group,
/// with `model` for chat and `reflection` for reflections, in the dialect of
/// any `OpenAI`-compatible service.
pub(crate) fn offered(
    model: &str,
    reflection: Option<&str>,
    tokens: u32,
    effort: Option<&str>,
) -> Value {
    json!({"enabled": true, "model": model, "reflection_model": reflection.unwrap_or(model),
        "reflection_max_tokens": tokens, "reasoning_effort": effort, "dialect": "openai",
        "month": {"input_tokens": 0, "output_tokens": 0, "cost_estimated": false}})
}

/// The stand-in service's gateway: `status` at `/v1/assistant`, and the
/// stand-in model service's `routes` beneath `/v1/assistant/openai`, as the
/// service forwards them.
pub(crate) fn gateway(status: Value, routes: Router) -> Router {
    Router::new()
        .route(
            "/v1/assistant",
            get(move || {
                let status = status.clone();
                async move { Json(status) }
            }),
        )
        .nest("/v1/assistant/openai", routes)
}

/// The machine credential the stand-in services' configurations name.
pub(crate) fn credential() -> String {
    format!("Bearer {}", std::env::var("HOME").unwrap())
}

/// One project with an earlier address and a folder joined by hand.
pub(crate) fn projects() -> Value {
    json!({"projects":[{"key":"github.com/acme/atlas","name":"Atlas","colour":"chart-2","icon":"rocket",
        "aliases":[{"identifier":{"kind":"repository","address":"github.com/sam/atlas"},"source":"detected","created_at":1},
            {"identifier":{"kind":"folder","node_id":"local","path":"/home/sam/scratch/atlas"},"source":"confirmed","created_at":2}],
        "chats":3,"records":1}]})
}
