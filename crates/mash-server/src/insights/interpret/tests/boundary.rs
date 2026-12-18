use crate::test_support::{Service, client};
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::sync::Notify;

#[derive(Default)]
struct Provider {
    calls: AtomicUsize,
    arrived: Notify,
    resume: Notify,
}

fn chat(id: &str) -> mash_ingest::Chat {
    let dialogue = [
        (
            mash_model::role::Role::User,
            "Please use descriptive names.",
        ),
        (
            mash_model::role::Role::Assistant,
            "I will use descriptive names.",
        ),
        (mash_model::role::Role::Tool, "private raw tool data"),
    ];
    let messages = (0_i64..)
        .zip(dialogue)
        .map(|(index, (role, content))| mash_ingest::NormalizedMessage {
            source: None,
            id: format!("{id}-msg-{index}"),
            ordinal: index,
            context: mash_model::message_context::MessageContext::Root,
            role,
            content: content.into(),
            dialogue_text: None,
            created_at: Some(1000 + index),
            attachments: Vec::new(),
            tools: mash_model::tools::Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        })
        .collect::<Vec<_>>();
    mash_ingest::Chat {
        id: id.into(),
        provider: mash_model::provider::Provider::Codex,
        source: mash_ingest::SourceIdentity::file(id),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: Some("Interpretation fixture".into()),
        created_at: Some(1000),
        updated_at: Some(1002),
        messages: messages.into(),
    }
}

async fn reply(
    provider: Arc<Provider>,
    headers: HeaderMap,
    body: Value,
) -> (StatusCode, Json<Value>) {
    assert_eq!(headers["authorization"], "Bearer fixture-assistant-key");
    provider.calls.fetch_add(1, Ordering::SeqCst);
    assert_eq!(body["stream"], false);
    assert!(body.get("tools").is_none());
    let input: Value =
        serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
    match input["question"].as_str().unwrap() {
        "fail" => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":"private model refusal"})),
            );
        }
        "credits" => {
            return (
                StatusCode::PAYMENT_REQUIRED,
                Json(json!({"error":"private account 12345"})),
            );
        }
        "cutoff" => {
            return (
                StatusCode::OK,
                Json(json!({"choices":[{"message":{},"finish_reason":"length"}]})),
            );
        }
        "stale" => {
            provider.arrived.notify_one();
            provider.resume.notified().await;
        }
        _ => {}
    }
    let result = if input["kind"] == "sql" {
        assert_eq!(input["messages"], json!([]));
        assert!(
            input["schema"]["tables"]
                .as_array()
                .unwrap()
                .iter()
                .any(|table| table["name"] == "chats")
        );
        assert!(
            body["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("read-only PostgreSQL SELECT")
        );
        json!({"sql":"SELECT count(*) FROM chats","groups":[]})
    } else {
        let messages = input["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        assert!(!input.to_string().contains("private raw tool data"));
        let evidence: Vec<_> = messages
            .iter()
            .map(|message| {
                json!({
                    "source_id":message["source_id"],"chat_id":message["chat_id"],
                    "message_id":message["message_id"],"quote":"descriptive names"
                })
            })
            .collect();
        json!({"sql":null,"groups":[{"title":"Names","summary":"Descriptive names were requested.",
            "evidence":evidence,"measurements":[]}]})
    };
    (
        StatusCode::OK,
        Json(
            json!({"choices":[{"message":{"content":result.to_string()},"finish_reason":"stop"}]}),
        ),
    )
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn interpretation_reads_canonical_dialogue_and_calls_the_model_once_with_consent() {
    let provider = Arc::new(Provider::default());
    let mock = provider.clone();
    let router = Router::new().route(
        "/v1/chat/completions",
        post(move |headers, Json(body)| reply(mock.clone(), headers, body)),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    eprintln!("Interpretation fixture: start disposable service");
    let service = Service::start_analytics_with_assistant(directory.path(), &base_url).await;
    eprintln!("Interpretation fixture: ingest dialogue");
    service.seed_history(&chat("initial")).await;
    let url = format!("{}/v1/analytics/interpret", service.url);
    let token = std::env::var("MASH_TEST_API_TOKEN").unwrap();
    let request =
        |kind, question, consent| json!({"kind":kind,"question":question,"consent":consent});
    let client = client();
    let post = |kind, question, consent| {
        client
            .post(&url)
            .bearer_auth(&token)
            .json(&request(kind, question, consent))
            .timeout(std::time::Duration::from_secs(30))
    };
    let repeated = "repeated_instructions";

    let denied = client
        .post(&url)
        .json(&request(repeated, "question", true))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
    let refused = post(repeated, "question", false).send().await.unwrap();
    assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
    assert_eq!(provider.calls.load(Ordering::SeqCst), 0);

    eprintln!("Interpretation fixture: check grounded dialogue and SQL draft");
    let response = post(repeated, "question", true)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let response: Value = response.json().await.unwrap();
    assert_eq!(response["analyzed_messages"], 2);
    assert_eq!(
        response["groups"][0]["evidence"].as_array().unwrap().len(),
        2
    );
    let response = post("sql", "count", true)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let response: Value = response.json().await.unwrap();
    assert_eq!(response["sql"], "SELECT count(*) FROM chats");
    assert_eq!(response["analyzed_messages"], 0);
    assert_eq!(provider.calls.load(Ordering::SeqCst), 2);

    eprintln!("Interpretation fixture: check refusal, credit and cutoff responses");
    for (question, guidance) in [
        ("fail", "refused the request"),
        ("credits", "needs more credits"),
        ("cutoff", "ran out of room"),
    ] {
        let before = provider.calls.load(Ordering::SeqCst);
        let failed = post(repeated, question, true).send().await.unwrap();
        assert_eq!(failed.status(), StatusCode::BAD_REQUEST);
        let error = failed.text().await.unwrap();
        assert!(error.contains(guidance), "{error}");
        assert!(!error.contains("private"));
        assert_eq!(provider.calls.load(Ordering::SeqCst), before + 1);
    }

    eprintln!("Interpretation fixture: race the model reply with fresh ingestion");
    let stale = tokio::spawn(post(repeated, "stale", true).send());
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        provider.arrived.notified(),
    )
    .await
    .unwrap();
    service.seed_history(&chat("later")).await;
    provider.resume.notify_one();
    let response = stale.await.unwrap().unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let stale: mash_model::AppError = response.json().await.unwrap();
    assert_eq!(stale.error.kind, mash_model::ErrorKind::SourceChanged);
    assert_eq!(provider.calls.load(Ordering::SeqCst), 6);
    task.abort();
}
