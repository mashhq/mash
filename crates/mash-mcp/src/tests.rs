use super::*;
use crate::test_support::create_valid_model_marker as install_test_marker;
use rmcp::model::CallToolRequestParams;
use serde_json::json;

mod analytics_builder;
mod assistant;
mod attachments;
mod chats;
mod coverage;
mod decisions_and_changes;
mod export;
mod fusion;
mod guidance;
mod incomplete;
mod insights_app;
mod output;
mod paging;
mod rebuild;
mod record_progress;
mod records;
mod redaction;
mod runtime;
mod selections;
mod service;
mod skill;
mod usage;
mod vector;
mod view;
mod view_fixture;
mod workflows;

#[tokio::test]
async fn exact_mcp_search_bypasses_model_permits_and_uses_service_filters() {
    let directory = tempfile::tempdir().unwrap();
    let queries = Arc::new(std::sync::Mutex::new(Vec::new()));
    let captured = queries.clone();
    let router = axum::Router::new().route(
        "/v1/search",
        axum::routing::post(
            move |axum::Json(request): axum::Json<crate::shared::protocol::Search>| {
                captured.lock().unwrap().push(request);
                async {
                    axum::Json(crate::shared::protocol::Candidates {
                        lexical: Vec::new(),
                        semantic: Vec::new(),
                        documents: Vec::new(),
                    })
                }
            },
        ),
    );
    let fixture = service::Fixture::start(
        directory.path(),
        router,
        "[views.build]\nrepresentations='lexical-only'\n[views.query]\nintent='exact-mention'\n",
    )
    .await;
    let server = &fixture.mash;
    let result = tokio::time::timeout(
        crate::test_support::HANG_GUARD,
        server.search(Parameters(Search {
            detail: Detail::Extended,
            query: "for".into(),
            intent: None,
            limit: Some(1),
            offset: None,
            fusion: None,
            ranking: None,
            vector_policy: None,
            diagnostics: true,
            unit: Some(crate::search_results::SearchUnit::Messages),
            filters: crate::search_filter::Selection {
                provider: vec![crate::provider::Provider::Codex],
                role: vec![crate::role::Role::User],
                filter: Some(crate::search_filter::Filter::Not(Box::new(
                    crate::search_filter::Filter::Project(vec!["private-filter-canary".into()]),
                ))),
                ..Default::default()
            },
        })),
    )
    .await
    .unwrap();
    assert_ne!(result.is_error, Some(true));
    let data = result.structured_content.unwrap();
    assert_eq!(data["intent"], "exact-mention");
    assert_eq!(data["realized_mode"], "lexical");
    assert_eq!(data["results"], json!([]));
    assert_eq!(data["diagnostics"]["intent"], "exact-mention");
    assert_eq!(
        data["diagnostics"]["selected_artifacts"],
        json!(["metadata", "lexical"])
    );
    assert!(data["diagnostics"].get("fusion").is_none());
    assert_eq!(
        data["diagnostics"]["filter_fields"],
        json!(["provider", "role", "project"])
    );
    assert!(
        !serde_json::to_string(&data["diagnostics"])
            .unwrap()
            .contains("private-filter-canary")
    );
    let stages = data["diagnostics"]["stages"].as_array().unwrap();
    assert_eq!(stages.len(), 2);
    assert_eq!(stages[0]["stage"], "shared-candidates");
    assert_eq!(stages[0]["items_out"], 0);
    assert_eq!(stages[0]["filters_before_limit"], true);
    assert_eq!(stages[1]["stage"], "fusion");
    assert_eq!(stages[1]["items_out"], 0);
    assert_eq!(stages[1]["filters_before_limit"], false);
    let queries = queries.lock().unwrap();
    assert_eq!(queries.len(), 1);
    assert_eq!(queries[0].query, "for");
    assert_eq!(queries[0].intent, crate::views::exact::Intent::ExactMention);
    assert_eq!(queries[0].vector, [] as [f64; 0]);
    assert!(
        serde_json::to_string(&queries[0].filter)
            .unwrap()
            .contains("private-filter-canary")
    );
    assert!(!directory.path().join("index.sqlite3").exists());
}

#[tokio::test]
async fn typed_search_requests_validate_before_touching_models_or_storage() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    std::fs::write(&config, "version=1\nproviders={}\n[server]\napi_url='http://127.0.0.1:9'\ngroup_id='group'\nnode_id='machine'\ntoken_env='MASH_TEST_API_TOKEN'\n").unwrap();
    let database = dir.path().join("missing.sqlite3");
    let models = dir.path().join("missing-models");
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: Some(models.clone()),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    for filter in [
        crate::search_filter::Filter::Project(vec![String::new()]),
        crate::search_filter::Filter::Node(vec![String::new()]),
    ] {
        let result = server
            .search(Parameters(Search {
                detail: Detail::Extended,
                query: "--models-dir=untrusted".into(),
                intent: None,
                limit: None,
                offset: None,
                fusion: None,
                ranking: None,
                vector_policy: None,
                diagnostics: false,
                unit: Some(crate::search_results::SearchUnit::Chats),
                filters: crate::search_filter::Selection {
                    provider: vec![Provider::Codex],
                    filter: Some(filter),
                    ..Default::default()
                },
            }))
            .await;
        assert_eq!(result.is_error, Some(true));
        assert_eq!(result.structured_content.unwrap()["error"]["kind"], "usage");
    }
    let result = server
        .search(Parameters(Search {
            detail: Detail::Extended,
            query: "wie konfiguriere ich den gemeinsamen Suchindex".into(),
            intent: Some(crate::views::exact::Intent::RelatedDiscussion),
            limit: None,
            offset: None,
            fusion: None,
            ranking: None,
            vector_policy: None,
            diagnostics: false,
            unit: Some(crate::search_results::SearchUnit::Chats),
            filters: crate::search_filter::Selection::default(),
        }))
        .await;
    assert_eq!(result.is_error, Some(true));
    let error = result.structured_content.unwrap();
    assert_eq!(error["error"]["kind"], "usage");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("German")
    );
    assert!(!database.exists());
    assert!(!models.exists());
}

async fn wire_send(
    writer: &mut tokio::io::WriteHalf<tokio::io::DuplexStream>,
    value: serde_json::Value,
) {
    use tokio::io::AsyncWriteExt;
    let mut bytes = serde_json::to_vec(&value).unwrap();
    bytes.push(b'\n');
    writer.write_all(&bytes).await.unwrap();
}

async fn wire_next(
    reader: &mut tokio::io::BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
) -> serde_json::Value {
    use tokio::io::AsyncBufReadExt;
    let mut line = String::new();
    tokio::time::timeout(
        // Full-suite SQLite/inference contention can delay a wire response;
        // this deadline detects a stalled session, not product latency.
        std::time::Duration::from_secs(15),
        reader.read_line(&mut line),
    )
    .await
    .unwrap()
    .unwrap();
    serde_json::from_str(&line).unwrap()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "wire-level handshake, live progress, token omission, and failure form one session"
)]
#[ignore = "service-level: requires disposable PostgreSQL and Qdrant (MASH_TEST_*); run via just test-mcp-service"]
async fn qdrant_indexing_streams_correlated_progress_before_the_tool_result() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let database = dir.path().join("index.sqlite3");
    let models = dir.path().join("models");
    let backend = mash_server::test_support::Service::start(dir.path()).await;
    std::fs::write(&config, backend.configuration()).unwrap();
    install_test_marker(&models);
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: Some(models.clone()),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let gate = server.gate.clone();
    let held = gate.lock().await;
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let serving = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let (read, mut write) = tokio::io::split(client_io);
    let mut read = tokio::io::BufReader::new(read);
    // Use the wire directly: rmcp's client replaces caller-supplied tokens
    // and adds one even when none was requested.
    wire_send(&mut write, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"progress-test","version":"1"}}})).await;
    assert_eq!(wire_next(&mut read).await["id"], 1);
    wire_send(
        &mut write,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    let server = serving.await.unwrap();
    wire_send(&mut write, json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"index","arguments":{},"_meta":{"progressToken":"index-one"}}})).await;
    let waiting = wire_next(&mut read).await;
    assert_eq!(waiting["method"], "notifications/progress");
    assert_eq!(waiting["params"]["progressToken"], "index-one");
    assert_eq!(
        waiting["params"]["_meta"]["io.getmash/index-progress"]["phase"],
        "waiting-for-index"
    );
    assert!(
        !database.exists(),
        "progress arrives while indexing is still queued"
    );
    drop(held);
    let mut previous = waiting["params"]["progress"].as_f64().unwrap();
    let mut complete = false;
    loop {
        let message = wire_next(&mut read).await;
        if message.get("id").is_some() {
            assert_eq!(message["id"], 2);
            assert_ne!(message["result"]["isError"], true);
            assert_eq!(
                message["result"]["structuredContent"]["uploaded_sources"],
                0
            );
            break;
        }
        assert_eq!(message["method"], "notifications/progress");
        let event: rmcp::model::ProgressNotificationParam =
            serde_json::from_value(message["params"].clone()).unwrap();
        assert_eq!(
            event.progress_token,
            rmcp::model::ProgressToken(rmcp::model::NumberOrString::String("index-one".into()))
        );
        assert!(event.progress > previous);
        assert!(
            event.total.is_none(),
            "phase totals are not an overall total"
        );
        previous = event.progress;
        let metadata: crate::progress::Event =
            serde_json::from_value(event.meta.unwrap()["io.getmash/index-progress"].clone())
                .unwrap();
        if metadata.phase == crate::progress::Phase::Complete {
            complete = true;
            assert_eq!(metadata.eta_seconds, Some(0));
            assert!(event.message.unwrap().contains("ETA 0m 00s"));
        }
    }
    assert!(complete, "completion progress precedes the tool result");
    wire_send(&mut write, json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"index","arguments":{}}})).await;
    let result = wire_next(&mut read).await;
    assert_eq!(result["id"], 3, "no token means no unsolicited progress");
    assert_ne!(result["result"]["isError"], true);
    std::fs::remove_file(models.join("dummy-model")).unwrap();
    wire_send(&mut write, json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"index","arguments":{},"_meta":{"progressToken":42}}})).await;
    let event = wire_next(&mut read).await;
    assert_eq!(event["params"]["progressToken"], 42);
    assert_eq!(event["params"]["progress"], 1.0);
    // Indexing no longer stops for missing models: it reads history and
    // reports progress under the same token. With nothing new to embed here,
    // the missing models do not come up at all.
    let result = loop {
        let message = wire_next(&mut read).await;
        if message.get("id").is_some() {
            break message;
        }
        assert_eq!(message["params"]["progressToken"], 42);
    };
    assert_eq!(result["id"], 4);
    assert_ne!(result["result"]["isError"], true, "{result}");
    assert_eq!(result["result"]["structuredContent"]["uploaded_sources"], 0);
    drop(write);
    drop(read);
    server.waiting().await.unwrap();
    assert!(!database.exists());
    backend.cleanup().await;
}

#[test]
fn the_lean_set_offers_only_tools_that_find_and_read() {
    let all = Mash::offering(Offered::All, true).list_all();
    let lean = Mash::offering(Offered::Lean, true).list_all();
    let mut names: Vec<&str> = lean.iter().map(|tool| tool.name.as_ref()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "get_record",
            "help",
            "list_chats",
            "list_records",
            "recall_records",
            "search",
            "status",
            "view"
        ]
    );
    assert!(lean.iter().all(|tool| {
        tool.annotations
            .as_ref()
            .and_then(|annotations| annotations.read_only_hint)
            == Some(true)
    }));
    // The same definitions as the full set, less than half of it in all.
    let size = |tools: &[rmcp::model::Tool]| serde_json::to_string(tools).unwrap().len();
    assert!(lean.iter().all(|tool| all.contains(tool)));
    assert!(
        size(&lean) * 2 < size(&all),
        "{} of {}",
        size(&lean),
        size(&all)
    );
    // Every tool is placed once in the reference's groups (reference.rs), so
    // that list, not a number kept here by hand, says how many there are.
    let grouped: usize = crate::reference::GROUPS
        .iter()
        .map(|(_, names)| names.len())
        .sum();
    assert_eq!(all.len(), grouped);
}

mod discovery;
mod empty;
