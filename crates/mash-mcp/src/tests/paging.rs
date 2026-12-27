use super::*;

async fn seed(backend: &mash_server::test_support::Service) {
    backend
        .seed(&crate::ingest::Chat {
            id: "thread".into(),
            provider: Provider::Codex,
            source: crate::ingest::SourceIdentity::file("fixture"),
            claude_lineage: None,
            origin: mash_ingest::subagent::Origin::default(),
            title_origin: None,
            timestamp_origins: None,
            project: None,
            repository: None,
            title: Some("needle discussion".into()),
            created_at: Some(1),
            updated_at: Some(5),
            messages: (0..5_u8)
                .map(|ordinal| crate::ingest::NormalizedMessage {
                    source: None,
                    id: format!("message-{ordinal}"),
                    ordinal: ordinal.into(),
                    context: crate::message_context::MessageContext::default(),
                    role: crate::role::Role::User,
                    content: format!(
                        "needle {} message {ordinal}",
                        "hay ".repeat(usize::from(5 - ordinal))
                    ),
                    dialogue_text: None,
                    created_at: Some(i64::from(ordinal) + 1),
                    attachments: Vec::new(),
                    tools: crate::tools::Activity::default(),
                    origin: mash_model::message_origin::MessageOrigin::Person,
                })
                .collect::<Vec<_>>()
                .into(),
        })
        .await;
}

fn ids(page: &serde_json::Value) -> Vec<String> {
    page["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
#[ignore = "service-level: requires disposable PostgreSQL and Qdrant (MASH_TEST_*); run via just test-mcp-service"]
async fn sdk_search_pages_continue_from_next_offset() {
    let directory = tempfile::tempdir().unwrap();
    let backend = mash_server::test_support::Service::start(directory.path()).await;
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "{}\n[views.query]\nintent='exact-mention'\nunit='messages'\n",
            backend.configuration()
        ),
    )
    .unwrap();
    seed(&backend).await;
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: Some(directory.path().join("missing-models")),
        }),
        gate: Arc::default(),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
    };
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let serving = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let client = ().serve(client_io).await.unwrap();
    let service = serving.await.unwrap();
    let search = |arguments: serde_json::Value| {
        let mut request = json!({"query":"needle","diagnostics":true});
        request
            .as_object_mut()
            .unwrap()
            .extend(arguments.as_object().unwrap().clone());
        client.call_tool(
            CallToolRequestParams::new("search")
                .with_arguments(request.as_object().unwrap().clone()),
        )
    };
    let whole = search(json!({})).await.unwrap().structured_content.unwrap();
    assert_eq!(whole["next_offset"], serde_json::Value::Null);
    let expected = ids(&whole);
    assert_eq!(expected.len(), 5);
    let mut paged = Vec::new();
    let mut offset = 0;
    loop {
        let page = search(json!({"limit":2, "offset":offset})).await.unwrap();
        assert_ne!(page.is_error, Some(true), "{page:?}");
        let readable = page.content[0].as_text().unwrap().text.clone();
        let page = page.structured_content.unwrap();
        assert_eq!(page["diagnostics"]["offset"], offset);
        assert_eq!(page["diagnostics"]["limit"], 2);
        paged.extend(ids(&page));
        let Some(next) = page["next_offset"].as_u64() else {
            assert!(!readable.contains("Next offset"));
            break;
        };
        assert!(readable.contains(&format!("Next offset: {next}")));
        offset = next;
    }
    assert_eq!(offset, 4, "the last page starts at the fifth result");
    assert_eq!(paged, expected);
    for invalid in [
        json!({"offset":50}),
        json!({"limit":0}),
        json!({"limit":201}),
    ] {
        let rejected = search(invalid).await.unwrap();
        assert_eq!(rejected.is_error, Some(true), "{rejected:?}");
        assert!(
            rejected.content[0]
                .as_text()
                .unwrap()
                .text
                .contains("search pages require")
        );
    }
    client.cancel().await.unwrap();
    service.cancel().await.unwrap();
    backend.cleanup().await;
}
