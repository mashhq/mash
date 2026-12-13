//! Mixed native/custom histories at the two served protocol boundaries.
use super::*;

async fn post(
    fixture: &Fixture,
    version: u16,
    path: &str,
    body: &impl serde::Serialize,
) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{}/v1/{path}", fixture.service.url))
        .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
        .header(mash_model::service_protocol::PROTOCOL_HEADER, version)
        .json(body)
        .send()
        .await
        .unwrap()
}

pub(super) async fn verify(fixture: &Fixture, source: &Path) {
    native_source(fixture, source);
    fixture.index().await.unwrap();
    let request = crate::chat_catalog::Request {
        limit: 1,
        ..Default::default()
    };
    let old = post(fixture, 3, "chats", &request).await;
    let status = old.status();
    let body = old.text().await.unwrap();
    assert!(status.is_success(), "{status}: {body}");
    let page: crate::chat_catalog::Page = serde_json::from_str(&body).unwrap();
    assert_eq!(page.chats.len(), 1);
    assert_eq!(page.chats[0].chat_id, "native");
    assert!(!body.contains("\"custom\""));
    let mixed = crate::chat_catalog::Request {
        agents: Some(crate::search_filter::Agents {
            providers: vec![Provider::Codex],
            exporters: vec!["reference".into()],
        }),
        ..Default::default()
    };
    let page = fixture
        .service
        .store
        .list_chats(&fixture.service.identity, mixed)
        .await
        .unwrap();
    assert_eq!(page.chats.len(), 2);

    let query =
        serde_json::json!({"query": "Hello", "intent": "exact-mention", "match_mode": "strict"});
    let old = post(fixture, 3, "search", &query).await;
    let status = old.status();
    let body = old.text().await.unwrap();
    assert!(status.is_success(), "{status}: {body}");
    let hits: crate::shared::protocol::Candidates = serde_json::from_str(&body).unwrap();
    assert_eq!(hits.lexical.len(), 1);
    assert_eq!(hits.lexical[0].chat_id, "native");
    assert!(!body.contains("\"custom\""));

    let request = crate::analytics::SourceQuery::default();
    let old = post(fixture, 3, "analytics/source", &request).await;
    assert!(!old.status().is_success());
    let error: crate::AppError = old.json().await.unwrap();
    assert_eq!(error.error.kind, mash_model::ErrorKind::SchemaIncompatible);
    assert!(error.error.message.contains("Upgrade Mash"));
    let request = crate::analytics::SourceQuery {
        selection: Some(crate::analytics::Selection {
            exporters: Some(vec!["reference".into()]),
            ..Default::default()
        }),
        ..Default::default()
    };
    let current = post(fixture, 4, "analytics/source", &request).await;
    let status = current.status();
    let body = current.text().await.unwrap();
    assert!(status.is_success(), "{status}: {body}");
    let dataset: crate::analytics::Dataset = serde_json::from_str(&body).unwrap();
    assert_eq!(dataset.chats.len(), 1);
    assert_eq!(dataset.messages.len(), 5);
    assert_eq!(dataset.chats[0].agent, Provider::Custom);
}

fn native_source(fixture: &Fixture, source: &Path) {
    let path = source
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("native.jsonl");
    std::fs::write(&path, concat!(
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"native\",\"cwd\":\"/repo\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"Hello\"}]}}\n"
    )).unwrap();
    let config = fixture.paths.config.as_ref().unwrap();
    let content = std::fs::read_to_string(config).unwrap().replacen(
        "providers={",
        &format!("providers={{ codex={{ roots=[{path:?}] }},"),
        1,
    );
    std::fs::write(config, content).unwrap();
}
