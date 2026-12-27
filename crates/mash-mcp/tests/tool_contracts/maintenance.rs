use super::{Coverage, Fixture, Wire, assert_error, history::Source, json};
use axum::{Json, Router, http::HeaderMap, routing::post};
use serde_json::Value;
use std::path::Path;

pub(super) async fn exercise(fixture: &mut Fixture<'_>, root: &Path, source: &Source) {
    let status = fixture.data("status", json!({"detail":"extended"})).await;
    assert_eq!(status["configuration"]["loaded"], true);
    assert_eq!(status["server"]["state"], "ready");
    assert!(status["runtime"]["contract_fingerprint"].is_string());
    fixture
        .malformed("status", json!({"detail":"verbose"}))
        .await;

    let doctor = fixture.no_arguments("doctor", "healthy").await;
    assert!(doctor["healthy"].is_boolean());
    assert!(doctor["findings"][0]["state"].is_string(), "{doctor}");

    let archive = root.join("archive");
    let exported = fixture
        .data("export_history", json!({"directory":archive}))
        .await;
    assert_eq!(exported["machine"], "machine");
    assert_eq!(exported["manifest"]["chats"], 1);
    assert_eq!(exported["manifest"]["messages"], 1);
    fixture
        .malformed("export_history", json!({"directory":false}))
        .await;

    let forgotten = fixture
        .data("forget", json!({"chat_id":source.chat_id}))
        .await;
    assert_eq!(forgotten["id"], source.chat_id);
    assert_eq!(forgotten["forgotten"], true);
    assert!(forgotten["revision"].is_i64());
    fixture
        .usage(
            "forget",
            json!({"chat_id":" "}),
            "history ID cannot be empty",
        )
        .await;

    import(fixture.coverage, &archive).await;
}

pub(super) async fn local_tools(fixture: &mut Fixture<'_>, models: &Path) {
    let help = fixture.data("help", json!({"tool":"search"})).await;
    assert_eq!(help["tool"]["name"], "search");
    assert_eq!(help["tool"]["inputSchema"]["type"], "object");
    fixture
        .usage(
            "help",
            json!({"tool":"absent-fixture-tool"}),
            "absent-fixture-tool",
        )
        .await;
    fixture.malformed("help", json!({"tool":false})).await;

    let forwarded = fixture
        .data(
            "mash_call",
            json!({"tool":"help","arguments":{"tool":"search"}}),
        )
        .await;
    assert_eq!(forwarded["tool"], help["tool"]);
    assert_eq!(forwarded["examples"], help["examples"]);
    fixture
        .usage(
            "mash_call",
            json!({"tool":"mash_call"}),
            "cannot call itself",
        )
        .await;

    let tool = "models_install";
    let install = fixture.call(tool, json!({}), true).await;
    assert_error(tool, &install, "io", true, "");
    fixture.coverage.well_formed.insert(tool.to_owned());
    let omitted = fixture.call(tool, Value::Null, true).await;
    assert_eq!(omitted, install);
    fixture.coverage.boundary.insert(tool.to_owned());
    assert_eq!(std::fs::read_to_string(models).unwrap(), "fixture file");
}

async fn import(coverage: &mut Coverage, archive: &Path) {
    let root = tempfile::tempdir().unwrap();
    let backend = mash_server::test_support::Service::start(root.path()).await;
    let config = root.path().join("node.toml");
    std::fs::write(&config, backend.configuration()).unwrap();
    let mut wire = Wire::start(&config, &root.path().join("models")).await;
    let mut fixture = Fixture {
        wire: &mut wire,
        coverage,
    };
    let imported = fixture
        .data("import_history", json!({"directory":archive}))
        .await;
    assert_eq!(imported["search_ready"], true);
    assert_eq!(imported["receipt"]["chats"], 1);
    assert_eq!(imported["receipt"]["messages"], 1);
    fixture.malformed("import_history", json!({})).await;
    wire.close().await;
    backend.cleanup().await;
}

pub(super) async fn assistant(coverage: &mut Coverage) {
    let root = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = Router::new().route("/v1/assistant/ask", post(mashy));
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let config = root.path().join("node.toml");
    std::fs::write(&config, format!(
        "version=1\nproviders={{}}\n[server]\napi_url='http://{address}'\ngroup_id='group'\nnode_id='machine'\ntoken_env='MASH_TEST_API_TOKEN'\n"
    )).unwrap();
    let models = root.path().join("models");
    let mut wire = Wire::start(&config, &models).await;
    let mut fixture = Fixture {
        wire: &mut wire,
        coverage,
    };

    let mashy = fixture
        .data("ask_mashy", json!({"question":"Which port?"}))
        .await;
    assert_eq!(
        mashy["answer"],
        "[Port choice](chat:fixture?message=decision)."
    );
    assert_eq!(mashy["citations"], json!(["chat:fixture?message=decision"]));
    assert_eq!(mashy["outcome"]["status"], "complete");
    fixture
        .malformed("ask_mashy", json!({"question":false}))
        .await;

    wire.close().await;
    task.abort();
}

async fn mashy(
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ([(&'static str, &'static str); 1], &'static str) {
    assert_eq!(headers["x-mash-node"], "machine");
    assert_eq!(
        body["ask"]["messages"],
        json!([{"role":"user","content":"Which port?"}])
    );
    (
        [("content-type", "text/event-stream")],
        concat!(
            "data: {\"type\":\"text\",\"delta\":\"[Port choice](chat:fixture?message=decision).\"}\n\n",
            "data: {\"type\":\"done\",\"partial\":false}\n\n",
        ),
    )
}
