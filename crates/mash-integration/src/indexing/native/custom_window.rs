//! Mixed native/custom histories at the two served protocol boundaries.
use super::*;
use mash_model::service_protocol::{OLDEST_CLIENT, PROTOCOL};

async fn post(
    fixture: &Fixture,
    version: u32,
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
    let request = mash_app::chat_catalog::Request {
        limit: 10,
        ..Default::default()
    };
    let query =
        serde_json::json!({"query": "Hello", "intent": "exact-mention", "match_mode": "strict"});
    // Both served protocols know custom agents. Exercise the current window
    // and its immediate predecessor when the protocol advances.
    let unsupported = OLDEST_CLIENT - 1;
    for (path, body) in [
        ("chats", serde_json::to_value(&request).unwrap()),
        ("search", query.clone()),
        ("analytics/source", serde_json::json!({})),
    ] {
        let old = post(fixture, unsupported, path, &body).await;
        assert!(!old.status().is_success());
        let error: mash_model::AppError = old.json().await.unwrap();
        assert_eq!(error.error.kind, mash_model::ErrorKind::SchemaIncompatible);
        assert!(
            error
                .error
                .message
                .contains(&format!("protocol {unsupported}"))
        );
    }
    for version in OLDEST_CLIENT..=PROTOCOL {
        let response = post(fixture, version, "chats", &request).await;
        let status = response.status();
        let body = response.text().await.unwrap();
        assert!(status.is_success(), "{status}: {body}");
        let page: mash_app::chat_catalog::Page = serde_json::from_str(&body).unwrap();
        assert_eq!(page.chats.len(), 2);
        assert!(page.chats.iter().any(|chat| chat.chat_id == "native"));
        assert!(
            page.chats
                .iter()
                .any(|chat| chat.provider == Provider::Custom)
        );

        let response = post(fixture, version, "search", &query).await;
        let status = response.status();
        let body = response.text().await.unwrap();
        assert!(status.is_success(), "{status}: {body}");
        let hits: mash_app::shared::protocol::Candidates = serde_json::from_str(&body).unwrap();
        assert_eq!(hits.lexical.len(), 2);
        assert!(hits.lexical.iter().any(|hit| hit.chat_id == "native"));
        assert!(
            hits.lexical
                .iter()
                .any(|hit| hit.provider == Provider::Custom)
        );

        let selection = mash_app::analytics::SourceQuery {
            selection: Some(mash_app::analytics::Selection {
                exporters: Some(vec!["reference".into()]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let response = post(fixture, version, "analytics/source", &selection).await;
        let status = response.status();
        let body = response.text().await.unwrap();
        assert!(status.is_success(), "{status}: {body}");
        let dataset: mash_app::analytics::Dataset = serde_json::from_str(&body).unwrap();
        assert_eq!(dataset.chats.len(), 1);
        assert_eq!(dataset.messages.len(), 5);
        assert_eq!(dataset.chats[0].agent, Provider::Custom);
    }
    let mixed = mash_app::chat_catalog::Request {
        agents: Some(mash_app::search_filter::Agents {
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
