use super::*;
use rmcp::model::{
    ClientCapabilities, ClientConfig, Implementation, ReadResourceRequestParams, Resource,
};

const TOOL: &str = "insights_activity_chart";
const URI: &str = "ui://mash/insights-activity.html";
const MIME: &str = "text/html;profile=mcp-app";
const START: i64 = 1_767_225_600_000; // 2026-01-01 UTC
const END: i64 = START + 86_400_000;

struct AppHost;

impl rmcp::ClientHandler for AppHost {
    fn get_info(&self) -> ClientConfig {
        let extensions = [(
            "io.modelcontextprotocol/ui".to_owned(),
            serde_json::Map::from_iter([("mimeTypes".to_owned(), json!([MIME]))]),
        )]
        .into();
        let capabilities = ClientCapabilities::builder()
            .enable_extensions_with(extensions)
            .build();
        ClientConfig::new(capabilities, Implementation::new("app-fixture", "1.0"))
    }
}

fn mash(config: Option<std::path::PathBuf>) -> Mash {
    Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config,
            models_dir: None,
        }),
        gate: Arc::default(),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
    }
}

#[tokio::test]
async fn insights_app_resource_is_advertised_only_to_app_hosts() {
    let server = mash(None);
    let (server_io, host_io) = tokio::io::duplex(64 * 1024);
    let backend = server.clone();
    let serving = tokio::spawn(async move { backend.serve(server_io).await.unwrap() });
    let host = AppHost.serve(host_io).await.unwrap();
    let service = serving.await.unwrap();
    let tool = host
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .find(|tool| tool.name == TOOL)
        .unwrap();
    assert_eq!(tool.annotations.unwrap().read_only_hint, Some(true));
    let resources = host.list_all_resources().await.unwrap();
    if crate::insights_app::available() {
        assert_eq!(tool.meta.unwrap().0["ui"]["resourceUri"], URI);
        assert_eq!(resources.len(), 1);
        assert_eq!(resources[0].uri, URI);
        assert_eq!(resources[0].mime_type.as_deref(), Some(MIME));
        let resource = host
            .read_resource(ReadResourceRequestParams::new(URI))
            .await
            .unwrap();
        let content = serde_json::to_value(&resource.contents[0]).unwrap();
        assert_eq!(content["mimeType"], MIME);
        assert_eq!(
            content["_meta"]["ui"]["csp"],
            json!({"connectDomains":[],"resourceDomains":[],"frameDomains":[],"baseUriDomains":[]}),
        );
        let html = content["text"].as_str().unwrap();
        assert!(html.len() <= 1024 * 1024);
        assert!(html.contains("default-src 'none'; script-src 'sha256-"));
        assert!(!html.contains("<script src="));
    } else {
        assert!(tool.meta.is_none());
        assert_eq!(resources, Vec::<Resource>::new());
        assert!(
            host.read_resource(ReadResourceRequestParams::new(URI))
                .await
                .is_err()
        );
    }
    assert!(
        host.read_resource(ReadResourceRequestParams::new("ui://mash/other"))
            .await
            .is_err()
    );
    host.cancel().await.unwrap();
    service.waiting().await.unwrap();

    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let serving = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let client = ().serve(client_io).await.unwrap();
    let service = serving.await.unwrap();
    let tool = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .find(|tool| tool.name == TOOL)
        .unwrap();
    assert!(tool.meta.is_none());
    assert_eq!(
        client.list_all_resources().await.unwrap(),
        Vec::<Resource>::new()
    );
    assert!(
        client
            .read_resource(ReadResourceRequestParams::new(URI))
            .await
            .is_err()
    );
    let rejected = call(
        &client,
        TOOL,
        json!({"start":START,"end":END+1,"detail":true}),
    )
    .await;
    assert_eq!(rejected.is_error, Some(true));
    assert_eq!(
        rejected.structured_content.unwrap()["error"]["kind"],
        "usage"
    );
    client.cancel().await.unwrap();
    service.waiting().await.unwrap();
}

async fn call(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ()>,
    tool: &'static str,
    args: serde_json::Value,
) -> rmcp::model::CallToolResult {
    client
        .call_tool(
            CallToolRequestParams::new(tool).with_arguments(args.as_object().unwrap().clone()),
        )
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "service-level: requires disposable PostgreSQL and Qdrant (MASH_TEST_*); run via just test-mcp-service"]
async fn insights_app_reads_a_bounded_authorized_chart_and_masked_details() {
    let directory = tempfile::tempdir().unwrap();
    let backend = mash_server::test_support::Service::start(directory.path()).await;
    let chats = directory.path().join("chats");
    std::fs::create_dir(&chats).unwrap();
    for (number, timestamp) in (0..35).map(|index| {
        let time = if index == 34 {
            "2026-01-02T00:00:00Z"
        } else {
            "2026-01-01T00:00:00Z"
        };
        (index, time)
    }) {
        let id = format!("fixture-{number:02}");
        let message = json!({
            "type":"user",
            "sessionId":id,
            "uuid":format!("message-{number}"),
            "timestamp": timestamp,
            "message":{"role":"user","content":"Review plan password=\"hunter2\""},
        });
        std::fs::write(chats.join(format!("{id}.jsonl")), format!("{message}\n")).unwrap();
    }
    let config = directory.path().join("node.toml");
    std::fs::write(
        &config,
        format!(
            "{}\n[providers.claude-code]\nroots=['{}']\n",
            backend.configuration().replace("providers={}\n", ""),
            chats.display()
        ),
    )
    .unwrap();
    let server = mash(Some(config));
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let serving = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let client = ().serve(client_io).await.unwrap();
    let service = serving.await.unwrap();
    let indexed = call(&client, "index", json!({"all_history":true})).await;
    assert_ne!(indexed.is_error, Some(true), "{indexed:?}");
    let chart = call(
        &client,
        TOOL,
        json!({"start":START,"end":END,"nodes":["machine"]}),
    )
    .await;
    assert_ne!(chart.is_error, Some(true), "{chart:?}");
    let data = chart.structured_content.unwrap();
    assert_eq!(data["rows"], json!([["2026-01-01", 34]]));
    assert_eq!(data["visualization"]["type"], "bar");
    assert_eq!(data["truncated"], false);
    let detail = call(
        &client,
        TOOL,
        json!({"start":START,"end":END,"detail":true}),
    )
    .await;
    assert_ne!(detail.is_error, Some(true), "{detail:?}");
    assert!(!serde_json::to_string(&detail).unwrap().contains("hunter2"));
    let data = detail.structured_content.unwrap();
    assert_eq!(data["rows"].as_array().unwrap().len(), 32);
    assert_eq!(data["truncated"], true);
    assert!(data["rows"][0][0].as_str().unwrap().contains("Review plan"));
    assert!(data["visualization"].is_null());
    let denied = call(
        &client,
        TOOL,
        json!({"start":START,"end":END,"nodes":["unauthorized"]}),
    )
    .await;
    assert_eq!(denied.is_error, Some(true), "{denied:?}");
    client.cancel().await.unwrap();
    service.waiting().await.unwrap();
    backend.cleanup().await;
}
