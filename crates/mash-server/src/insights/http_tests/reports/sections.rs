//! Actual canonical rows feed native document reads and independently saved prose.
use super::*;
use axum::extract::FromRequestParts;
use mash_protocol::{
    analytics::{SourceQuery, Text},
    insights::{documents::Definition, reflection::Period},
};

async fn post(server: &Served, token: &str, protocol: u32, body: Value) -> Value {
    // Match the document client's deadline for canonical queries and durable sections.
    super::post_with_timeout(server, token, protocol, body, 120_000).await
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant endpoints"]
async fn native_document_http_reads_writes_and_refuses_forged_evidence_for_both_clients() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = crate::test_support::Service::start(directory.path()).await;
    fixture.seed(&chat()).await;
    let root = tempfile::tempdir().unwrap();
    let mut application = app();
    application.store = fixture.store.clone();
    application.insights_reports = Some(Arc::new(root.path().to_path_buf()));
    application.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
        blake3::hash(b"fixture-token"),
        fixture.identity.clone(),
    )]));
    let period = Period {
        start: "1970-01-01T00:00:00Z".into(),
        end: "1970-01-02T00:00:00Z".into(),
        time_zone: "UTC".into(),
    };
    let definition: Definition = serde_json::from_value(json!({"name":"Review","time_zone":"UTC",
        "scope":{"nodes":["machine"]},"sections":[{"type":"builtin","id":"summary","kind":"summary"}]})).unwrap();
    let mut selection = definition.scope.query_scope(&period).unwrap().selection();
    selection.text = Some(Text::Dialogue);
    let (mut parts, ()) = axum::http::Request::new(()).into_parts();
    let asking = crate::usage::Asking::from_request_parts(&mut parts, &())
        .await
        .unwrap();
    let dataset = crate::insights::source::read(
        &application,
        &fixture.identity,
        None,
        asking,
        &SourceQuery {
            nodes: definition.scope.nodes.clone(),
            selection: Some(selection),
        },
    )
    .await
    .unwrap_or_else(|error| panic!("{}", error.1.error.message));
    assert_eq!(dataset.messages.len(), 1);
    let source_revision = dataset.source_revision.clone();
    let mut lookup_app = application.clone();
    lookup_app.insights_reports = None;
    let lookup_server = serve(lookup_app, Probe::default()).await;
    let server = serve(application, Probe::default()).await;
    for protocol in protocols() {
        let body = json!({"operation":"document_read","definition":definition,"period":period,"dataset":dataset,
            "memory":{"records":[],"links":[]},"interruptions":[{"source_id":"machine","chat_id":"native-section","count":999}]});
        let read = post(&server, "fixture-token", protocol, body.clone()).await;
        assert_eq!(read["ok"], true, "{read}");
        let canonical = post(&server, "fixture-token", protocol, without_dataset(&body)).await;
        assert_eq!(canonical, read);
        assert_lookup(&lookup_server, protocol, &body, &read, &source_revision).await;
        assert_eq!(read["result"]["context"]["read"]["chats"], 1);
        assert_eq!(read["result"]["context"]["chats"][0]["interruptions"], 0);
        let mut write = body.clone();
        write["operation"] = json!("document_section");
        write["kind"] = json!("summary");
        write["draft"] = json!({"kind":"summary","headline":"A measured day","summary":"We worked with one agent."});
        write["model"] = json!("fixture-writer");
        write["expected_history_fingerprint"] =
            read["result"]["context"]["history_fingerprint"].clone();
        write["expected_source_revision"] = json!(source_revision);
        write["expected_memory_fingerprint"] = read["result"]["memory_fingerprint"].clone();
        let saved = post(&server, "fixture-token", protocol, write.clone()).await;
        assert_eq!(saved["ok"], true, "{saved}");
        assert_eq!(saved["result"]["state"], "current");
        assert_eq!(
            saved["result"]["saved"]["provenance"]["source_revision"],
            source_revision
        );
        let reread = post(&server, "fixture-token", protocol, body.clone()).await;
        assert_eq!(reread["result"]["sections"][0]["result"], saved["result"]);
        write["expected_source_revision"] = json!("stale revision");
        let unproven = post(&server, "fixture-token", protocol, without_dataset(&write)).await;
        assert_eq!(unproven["error"]["code"], "invalid_request", "{unproven}");
        let stale = post(&server, "fixture-token", protocol, write).await;
        assert_eq!(stale["error"]["code"], "report_history_changed", "{stale}");
        let mut forged = body;
        forged["dataset"]["messages"][0]["content"] =
            json!("Uploaded content cannot become report evidence.");
        let refused = post(&server, "fixture-token", protocol, forged).await;
        assert_eq!(refused["error"]["code"], "invalid_dataset", "{refused}");
    }
    let group = root.path().join(
        blake3::hash(fixture.identity.group_id.as_bytes())
            .to_hex()
            .as_str(),
    );
    assert!(group.join("sections").is_dir());
    fixture.cleanup().await;
}

async fn assert_lookup(
    server: &Served,
    protocol: u32,
    document: &Value,
    read: &Value,
    revision: &str,
) {
    let mut request = document.clone();
    request["operation"] = json!("document_lookup");
    request["lookup"] = json!({"kind":"search","query":" INDEXING ","by":"reader"});
    request["expected_source_revision"] = json!(revision);
    request["expected_history_fingerprint"] =
        read["result"]["context"]["history_fingerprint"].clone();
    let found = post(server, "fixture-token", protocol, request.clone()).await;
    let canonical = post(server, "fixture-token", protocol, without_dataset(&request)).await;
    assert_eq!(canonical, found);
    let source = &document["dataset"]["messages"][0]["source_id"];
    assert_eq!(
        found,
        json!({"ok":true,"result":{"more":false,"messages":[{
            "source_id":source,"chat_id":"native-section","message_id":"prompt",
            "role":"user","text":"Explain the indexing stall.","clipped":false
        }]}})
    );
    let mut stale = request.clone();
    stale["expected_history_fingerprint"] = json!("stale");
    let refused = post(server, "fixture-token", protocol, stale).await;
    assert_eq!(
        refused["error"]["code"], "report_evidence_changed",
        "{refused}"
    );
    request["dataset"]["messages"][0]["content"] = json!("Forged indexing evidence");
    let refused = post(server, "fixture-token", protocol, request).await;
    assert_eq!(refused["error"]["code"], "invalid_dataset", "{refused}");
}

fn without_dataset(request: &Value) -> Value {
    let mut request = request.as_object().unwrap().clone();
    for key in ["dataset", "memory", "interruptions"] {
        request.remove(key);
    }
    Value::Object(request)
}

pub(super) fn chat() -> mash_ingest::Chat {
    mash_ingest::Chat {
        id: "native-section".into(),
        provider: mash_model::provider::Provider::Codex,
        source: mash_ingest::SourceIdentity::file("native-section-fixture"),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: Some("A synthetic review".into()),
        created_at: None,
        updated_at: None,
        messages: vec![mash_ingest::NormalizedMessage {
            source: None,
            id: "prompt".into(),
            ordinal: 0,
            context: mash_model::message_context::MessageContext::Root,
            role: mash_model::role::Role::User,
            content: "Explain the indexing stall.".into(),
            dialogue_text: None,
            created_at: Some(1000),
            attachments: Vec::new(),
            tools: mash_model::tools::Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        }]
        .into(),
    }
}
