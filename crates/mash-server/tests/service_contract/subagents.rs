//! Subagent metadata remains machine-scoped through replacement and search.
use super::*;
use mash_model::{message_context::MessageContext, provider::Provider, role::Role};
use mash_silver::{
    NormalizedMessage,
    enrichment::{Evidence, Origin, Timestamps},
    ingestion::Chat,
    subagent::Subagent,
};
use serde_json::{Value, json};

async fn seed(service: &Service, id: &str, marker: Option<Subagent>, sequence: &mut u64) {
    super::native::seed_chat(
        service,
        Provider::Codex,
        Chat {
            delivery: None,
            id: id.into(),
            source_session: None,
            title: Some(format!("Title for {id}")),
            project: None,
            main_project: None,
            repository: None,
            created_at: None,
            updated_at: None,
            subagent: marker,
            ssh_copy: false,
            started: mash_model::chat_start::ChatStart::default(),
            enrichment: Evidence {
                version: 1,
                title: Some(Origin::Unknown),
                project: None,
                repository: None,
                timestamps: Some(Timestamps {
                    created_at: None,
                    updated_at: None,
                }),
            },
        },
        vec![NormalizedMessage {
            source: None,
            id: format!("{id}-message"),
            ordinal: 0,
            role: Role::User,
            context: MessageContext::Linear,
            content: "hello task".into(),
            dialogue_text: None,
            created_at: None,
            attachments: Vec::new(),
            tools: mash_model::tools::Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        }],
        sequence,
    )
    .await;
}

async fn chats(service: &Service, markers: bool, exclude: bool) -> Value {
    let mut request = service
        .request(reqwest::Method::POST, "chats", SECOND)
        .json(&json!({"exclude_subagents":exclude}));
    if markers {
        request = request.header(protocol::SUBAGENT_MARKERS_HEADER, "1");
    }
    let page: Value = request
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    page["chats"].clone()
}

fn chat<'a>(rows: &'a Value, id: &str) -> &'a Value {
    rows.as_array()
        .unwrap()
        .iter()
        .find(|row| row["chat_id"] == id)
        .unwrap()
}

#[tokio::test]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn http_subagent_markers_filter_search_and_source_replacement() {
    let service = Service::start();
    let mut sequence = 0;
    seed(&service, "parent", None, &mut sequence).await;
    seed(
        &service,
        "child",
        Some(Subagent {
            parent_chat_id: Some("parent".into()),
            label: Some("Tidy the docs".into()),
            role: Some("worker".into()),
            depth: Some(1),
            ..Default::default()
        }),
        &mut sequence,
    )
    .await;

    let marked = chats(&service, true, false).await;
    assert_eq!(chat(&marked, "child")["subagent"]["label"], "Tidy the docs");
    assert_eq!(
        chat(&marked, "child")["subagent"]["parent_title"],
        "Title for parent"
    );
    assert_eq!(chat(&marked, "parent")["subagents"], 1);
    for markers in [false, true] {
        let people = chats(&service, markers, true).await;
        assert_eq!(people.as_array().unwrap().len(), 1);
        assert_eq!(people[0]["chat_id"], "parent");
    }
    let older = chats(&service, false, false).await;
    assert!(chat(&older, "child").get("subagent").is_none());
    assert!(chat(&older, "parent").get("subagents").is_none());
    let catalog: Value = service
        .request(reqwest::Method::GET, "catalog", SECOND)
        .header(protocol::SUBAGENT_MARKERS_HEADER, "1")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(chat(&catalog, "child")["subagent"]["role"], "worker");
    let other: Value = service.get("catalog", OTHER).await.json().await.unwrap();
    assert_eq!(other, json!([]));

    let found: Value = service
        .json(
            "search",
            SECOND,
            &json!({
                "query":"hello", "intent":"exact-mention", "vector":[], "generation":""
            }),
        )
        .await;
    let child = chat(&found["lexical"], "child");
    assert_eq!(child["metadata"]["subagent"]["parent_chat_id"], "parent");
    assert_eq!(child["metadata"]["subagent"]["label"], "Tidy the docs");
    assert!(
        chat(&found["lexical"], "parent")["metadata"]
            .get("subagent")
            .is_none()
    );

    seed(&service, "child", None, &mut sequence).await;
    let people = chats(&service, true, true).await;
    assert_eq!(people.as_array().unwrap().len(), 2);
    assert!(chat(&people, "child").get("subagent").is_none());
    let parent: mash_storage::chat_catalog::Chat =
        serde_json::from_value(chat(&people, "parent").clone()).unwrap();
    assert_eq!(parent.subagents, 0);
    service.cleanup().await;
}
