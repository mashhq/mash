//! A real canonical forget between preparation and the final revision read.
use super::*;

fn chat() -> mash_ingest::Chat {
    mash_ingest::Chat {
        id: "prepare-race".into(),
        provider: mash_model::provider::Provider::Codex,
        source: mash_ingest::SourceIdentity::file("prepare-race-fixture"),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: Some("Preparation race".into()),
        created_at: None,
        updated_at: None,
        messages: vec![mash_ingest::NormalizedMessage {
            source: None,
            id: "prompt".into(),
            ordinal: 0,
            context: mash_model::message_context::MessageContext::Root,
            role: mash_model::role::Role::User,
            content: "Keep the source revision current when preparing this chat.".into(),
            dialogue_text: None,
            created_at: Some(1000),
            attachments: Vec::new(),
            tools: mash_model::tools::Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        }]
        .into(),
    }
}

async fn forget_race(action: &str) {
    let directory = tempfile::tempdir().unwrap();
    eprintln!("Prepare race: initialize disposable service");
    let fixture = crate::test_support::Service::start(directory.path()).await;
    eprintln!("Prepare race: seed canonical chat");
    fixture.seed(&chat()).await;
    let pause = Arc::new(PreparePause::default());
    let mut application = app(None);
    application.store = fixture.store.clone();
    application.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
        blake3::hash(b"fixture-token"),
        fixture.identity.clone(),
    )]));
    preview_matches_preparation(&serve(application.clone(), Probe::default()).await).await;
    application.prepare_pause = Some(pause.clone());
    let server = serve(application, Probe::default()).await;
    eprintln!("Prepare race: request admitted preparation");
    let url = server.url.clone();
    let body = serde_json::json!({"operation":"analysis","request":{
        "action":action,"topic_count":1
    }});
    let request = tokio::spawn(async move {
        client()
            .post(url)
            .bearer_auth("fixture-token")
            .timeout(Duration::from_secs(30))
            .json(&body)
            .send()
            .await
            .unwrap()
    });
    tokio::time::timeout(Duration::from_secs(10), pause.arrived.notified())
        .await
        .unwrap();
    eprintln!("Prepare race: CPU complete; commit canonical forget");
    let forgotten = fixture
        .store
        .forget(
            &fixture.identity,
            mash_protocol::shared::protocol::Forget {
                id: "prepare-race".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    assert!(forgotten.forgotten);
    eprintln!("Prepare race: forget committed; resume final revision read");
    pause.resume.notify_one();
    let response = request.await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response: serde_json::Value = response.json().await.unwrap();
    assert_eq!(response["ok"], false, "{response}");
    assert_eq!(response["error"]["code"], "source_changed");
    eprintln!("Prepare race: refusal checked; retire fixture");
    fixture.cleanup().await;
}

async fn preview_matches_preparation(server: &Served) {
    let request = |action, protocol: u32| {
        client()
            .post(&server.url)
            .bearer_auth("fixture-token")
            .header(
                mash_model::service_protocol::PROTOCOL_HEADER,
                protocol.to_string(),
            )
            .timeout(Duration::from_secs(30))
            .json(&serde_json::json!({"operation":"analysis","request":{"action":action}}))
            .send()
    };
    for protocol in [
        mash_model::service_protocol::PROTOCOL,
        mash_model::service_protocol::OLDEST_CLIENT,
    ] {
        let prepare: serde_json::Value = request("prepare", protocol)
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let preview: serde_json::Value = request("preview", protocol)
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(prepare["ok"], true, "{prepare}");
        let mut expected = prepare;
        let result = expected["result"].as_object_mut().unwrap();
        for field in ["units", "guidance", "acknowledgement_excluded"] {
            result.remove(field);
        }
        result.insert("kind".into(), serde_json::json!("preview"));
        assert_eq!(preview, expected);
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn insights_prepare_final_read_refuses_a_forget_after_cpu_work() {
    forget_race("prepare").await;
}

// The former NMF fit race was removed when fitting retired: it can no longer
// reach PreparePause. Stored hierarchy publication/selection has its own real
// canonical certificate and forget-race tests; the live Prepare race above stays.

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn stored_topics_http_final_read_refuses_a_forget_after_shaping() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = crate::test_support::Service::start(directory.path()).await;
    fixture.seed(&chat()).await;
    crate::stored_topics::tests::publish(&fixture).await;
    let before: serde_json::Value = crate::test_support::client()
        .post(format!("{}/v1/analytics/topics", fixture.url))
        .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(before["members"].as_array().unwrap().len(), 1);
    let pause = Arc::new(PreparePause::default());
    let mut application = app(None);
    application.store = fixture.store.clone();
    application.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
        blake3::hash(b"fixture-token"),
        fixture.identity.clone(),
    )]));
    application.prepare_pause = Some(pause.clone());
    let server = serve(application, Probe::default()).await;
    let url = server
        .url
        .replace("/v1/analytics/runtime", "/v1/analytics/topics");
    let request = tokio::spawn(async move {
        client()
            .post(url)
            .bearer_auth("fixture-token")
            .timeout(Duration::from_secs(30))
            .json(&serde_json::json!({}))
            .send()
            .await
            .unwrap()
    });
    tokio::time::timeout(Duration::from_secs(20), pause.arrived.notified())
        .await
        .unwrap();
    let forgotten = fixture
        .store
        .forget(
            &fixture.identity,
            mash_protocol::shared::protocol::Forget {
                id: "prepare-race".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    assert!(forgotten.forgotten);
    pause.resume.notify_one();
    let response = request.await.unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let response: serde_json::Value = response.json().await.unwrap();
    assert_eq!(response["error"]["kind"], "source-changed", "{response}");
    assert!(response.get("members").is_none());
    fixture.cleanup().await;
}
