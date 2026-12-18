//! Native reflection requests retain the authenticated HTTP boundary.
use super::*;

fn facts() -> serde_json::Value {
    serde_json::json!({
        "operation":"reflection_facts",
        "period":{"start":"1970-01-01T00:00:00Z", "end":"1970-01-02T00:00:00Z", "time_zone":"UTC"},
        "fingerprint":"an uploaded key never authorizes a cache read"
    })
}

#[tokio::test]
async fn insights_native_forget_serves_both_clients_without_python() {
    let probe = Probe::default();
    let server = serve(app(None), probe.clone()).await;
    for protocol in [
        mash_model::service_protocol::PROTOCOL,
        mash_model::service_protocol::OLDEST_CLIENT,
    ] {
        let response = client()
            .post(&server.url)
            .bearer_auth("fixture-token")
            .header(
                mash_model::service_protocol::PROTOCOL_HEADER,
                protocol.to_string(),
            )
            .json(&serde_json::json!({"operation":"reflection_forget","chat_ids":["chat"]}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response: serde_json::Value = response.json().await.unwrap();
        assert_eq!(
            response,
            serde_json::json!({"ok":true,"result":{"kind":"reflection_forget_result","removed":0}})
        );
    }
    let polls = probe.polls.load(Ordering::SeqCst);
    let response = client()
        .post(&server.url)
        .body(r#"{"operation":"reflection_forget","chat_ids":["chat"]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(probe.polls.load(Ordering::SeqCst), polls);
}

#[tokio::test]
async fn insights_native_reflection_facts_serve_current_and_previous_clients_without_python() {
    let server = serve(app(None), Probe::default()).await;
    for protocol in [
        mash_model::service_protocol::PROTOCOL,
        mash_model::service_protocol::OLDEST_CLIENT,
    ] {
        let response = client()
            .post(&server.url)
            .bearer_auth("fixture-token")
            .header(
                mash_model::service_protocol::PROTOCOL_HEADER,
                protocol.to_string(),
            )
            .json(&facts())
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response: serde_json::Value = response.json().await.unwrap();
        assert_eq!(response, serde_json::json!({"ok":true,"result":null}));
    }
    let response = client()
        .post(&server.url)
        .json(&facts())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn insights_native_reflection_machine_filter_cannot_select_another_group() {
    let root = tempfile::tempdir().unwrap();
    let mut application = app(None);
    application.insights_reports = Some(Arc::new(root.path().to_path_buf()));
    let server = serve(application, Probe::default()).await;
    let mut body = facts();
    body["nodes"] = serde_json::json!(["another-groups-machine"]);
    let response = client()
        .post(&server.url)
        .bearer_auth("fixture-token")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response: serde_json::Value = response.json().await.unwrap();
    assert_eq!(response["error"]["code"], "unknown_selection");
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
}

#[cfg(feature = "test-support")]
mod canonical {
    use super::*;
    use axum::extract::FromRequestParts;
    use mash_protocol::analytics::{QueryScope, SourceQuery, Text};

    fn section_copy(root: &std::path::Path, group: &str) -> std::path::PathBuf {
        use mash_protocol::insights::{document_sections::Saved, reflection::ChatRef};
        let corpus: serde_json::Value = serde_json::from_str(include_str!(
            "../reflection/sections/storage/codec-goldens.json"
        ))
        .unwrap();
        let mut saved: Saved =
            serde_json::from_str(corpus["cases"][0]["raw"].as_str().unwrap()).unwrap();
        saved.chats = vec![ChatRef {
            source_id: "fixture-proof".into(),
            chat_id: "reflection-http".into(),
        }];
        let directory = root.join(group).join("sections");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("owned-section-proof.json");
        std::fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
        path
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL and Qdrant endpoints"]
    async fn insights_native_reflection_http_uses_canonical_history_for_both_clients() {
        let directory = tempfile::tempdir().unwrap();
        let fixture = crate::test_support::Service::start(directory.path()).await;
        fixture.seed(&chat()).await;
        let root = tempfile::tempdir().unwrap();
        let mut application = app(None);
        application.store = fixture.store.clone();
        application.insights_reports = Some(Arc::new(root.path().to_path_buf()));
        application.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
            blake3::hash(b"fixture-token"),
            fixture.identity.clone(),
        )]));
        let (mut parts, ()) = axum::http::Request::new(()).into_parts();
        let asking = crate::usage::Asking::from_request_parts(&mut parts, &())
            .await
            .unwrap();
        let mut selection = QueryScope {
            start: Some(0),
            end: Some(86_400_000),
            ..QueryScope::default()
        }
        .selection();
        selection.text = Some(Text::Dialogue);
        let dataset = source::read(
            &application,
            &fixture.identity,
            None,
            asking,
            &SourceQuery {
                nodes: Some(vec!["machine".into()]),
                selection: Some(selection),
            },
        )
        .await
        .unwrap_or_else(|error| panic!("{}", error.1.error.message));
        let mut body = facts();
        body["operation"] = "reflection".into();
        body.as_object_mut().unwrap().remove("fingerprint");
        body["nodes"] = serde_json::json!(["machine"]);
        body["dataset"] = serde_json::to_value(dataset).unwrap();
        let server = serve(application, Probe::default()).await;
        for protocol in [
            mash_model::service_protocol::PROTOCOL,
            mash_model::service_protocol::OLDEST_CLIENT,
        ] {
            let response = client()
                .post(&server.url)
                .bearer_auth("fixture-token")
                .header(
                    mash_model::service_protocol::PROTOCOL_HEADER,
                    protocol.to_string(),
                )
                .timeout(Duration::from_secs(30))
                .json(&body)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let response: serde_json::Value = response.json().await.unwrap();
            assert_eq!(response["ok"], true, "{response}");
            assert_eq!(response["result"]["context"]["read"]["chats"], 1);
            assert_eq!(response["result"]["writeup_state"], "none");
        }
        // A previous-client dataset is only a claim; its text is never authority.
        // Use the other equivalent scope key so a valid cached canonical answer
        // cannot bypass the source-read assertion this case is testing.
        body["nodes"] = serde_json::Value::Null;
        body["dataset"]["messages"][0]["content"] = "Invented uploaded conversation".into();
        // This cache miss performs the same canonical reads as the valid
        // requests above; use their request allowance, not the five-second
        // helper intended for validators that never reach PostgreSQL.
        let response = client()
            .post(&server.url)
            .bearer_auth("fixture-token")
            .timeout(Duration::from_secs(30))
            .json(&body)
            .send()
            .await
            .unwrap();
        let response: serde_json::Value = response.json().await.unwrap();
        assert_eq!(response["error"]["code"], "invalid_dataset", "{response}");

        // Exercise the real canonical forget route, including its native file
        // hook. Seed an owned disposable copy even in unstamped test builds,
        // where facts caching is deliberately disabled.
        canonical_forget(root.path(), &fixture.identity.group_id, &server.url).await;
        fixture.cleanup().await;
    }

    async fn canonical_forget(root: &std::path::Path, group: &str, url: &str) {
        let group = blake3::hash(group.as_bytes()).to_hex();
        let private = root.join(group.as_str()).join("reflections");
        let forgotten_copy = private.join("owned-hook-proof.facts.json");
        std::fs::write(&forgotten_copy, b"synthetic private facts").unwrap();
        let other = root
            .join(blake3::hash(b"other-group").to_hex().as_str())
            .join("reflections");
        std::fs::create_dir_all(&other).unwrap();
        let retained_copy = other.join("owned-hook-proof.facts.json");
        std::fs::write(&retained_copy, b"other synthetic private facts").unwrap();
        let forgotten_section = section_copy(root, group.as_str());
        let retained_section = section_copy(root, blake3::hash(b"other-group").to_hex().as_str());
        let response = client()
            .post(url.replace("/analytics/runtime", "/forget"))
            .bearer_auth("fixture-token")
            .json(&serde_json::json!({"id":"reflection-http"}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response: serde_json::Value = response.json().await.unwrap();
        assert_eq!(response["forgotten"], true, "{response}");
        assert!(!forgotten_copy.exists());
        assert!(retained_copy.exists());
        assert!(!forgotten_section.exists());
        assert!(retained_section.exists());
    }

    fn chat() -> mash_ingest::Chat {
        mash_ingest::Chat {
            id: "reflection-http".into(),
            provider: mash_model::provider::Provider::Codex,
            source: mash_ingest::SourceIdentity::file("reflection-http-fixture"),
            claude_lineage: None,
            origin: mash_ingest::subagent::Origin::default(),
            title_origin: None,
            timestamp_origins: None,
            project: None,
            repository: None,
            title: Some("Reflection HTTP fixture".into()),
            created_at: None,
            updated_at: None,
            messages: vec![mash_ingest::NormalizedMessage {
                source: None,
                id: "person-prompt".into(),
                ordinal: 0,
                context: mash_model::message_context::MessageContext::Root,
                role: mash_model::role::Role::User,
                content: "Explain the indexing fsync stall and check its cause.".into(),
                dialogue_text: None,
                created_at: Some(1000),
                attachments: Vec::new(),
                tools: mash_model::tools::Activity::default(),
                origin: mash_model::message_origin::MessageOrigin::Person,
            }]
            .into(),
        }
    }
}
