//! Actual restricted reads through the native request composition, no Python.
use super::*;
use crate::insights::source;
use mash_protocol::analytics::{QueryScope, SourceQuery, Text};
mod privacy;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant endpoints"]
async fn reflection_service_measures_canonical_rows_and_refuses_uploaded_text() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = crate::test_support::Service::start(directory.path()).await;
    fixture.seed(&chat()).await;
    let mut app = crate::insights::http_tests::app(None);
    app.store = fixture.store.clone();
    app.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
        blake3::hash(b"fixture-token"),
        fixture.identity.clone(),
    )]));
    let signal = Arc::new(AtomicBool::new(false));
    let work = work(&signal);
    let period = mash_protocol::insights::reflection::Period {
        start: "1970-01-01T00:00:00Z".into(),
        end: "1970-01-02T00:00:00Z".into(),
        time_zone: "UTC".into(),
    };
    let mut selection = QueryScope {
        start: Some(0),
        end: Some(86_400_000),
        ..QueryScope::default()
    }
    .selection();
    selection.text = Some(Text::Dialogue);
    let dataset = source::read(
        &app,
        &fixture.identity,
        None,
        asking().await,
        &SourceQuery {
            nodes: Some(vec!["machine".into()]),
            selection: Some(selection),
        },
    )
    .await
    .unwrap_or_else(|error| panic!("{}", error.1.error.message));
    assert_eq!(dataset.messages.len(), 2);
    let mut body = serde_json::json!({"operation":"reflection", "period":period,
        "nodes":["machine"],"dataset":dataset,
        "memory":{"records":[],"links":[]},
        "interruptions":[{"source_id":"machine","chat_id":"reflection-signals","count":999}]
    });
    let input = input::decode(&serde_json::to_vec(&body).unwrap(), &work)
        .unwrap()
        .unwrap();
    let root = tempfile::tempdir().unwrap();
    let response = answer(&app, &fixture.identity, root.path(), input, signal.clone()).await;
    assert_eq!(response["ok"], true, "{response}");
    assert_eq!(response["result"]["context"]["read"]["chats"], 1);
    assert_eq!(
        response["result"]["context"]["chats"][0]["interruptions"],
        1
    );
    assert_eq!(response["result"]["writeup_state"], "none");
    assert!(
        root.path()
            .join(
                blake3::hash(fixture.identity.group_id.as_bytes())
                    .to_hex()
                    .as_str()
            )
            .join("reflections")
            .is_dir()
    );
    body["dataset"]["messages"][0]["content"] =
        "Poisoned uploaded dialogue must never become canonical facts".into();
    let input = input::decode(&serde_json::to_vec(&body).unwrap(), &work)
        .unwrap()
        .unwrap();
    let response = answer(&app, &fixture.identity, root.path(), input, signal).await;
    assert_eq!(response["error"]["code"], "invalid_dataset", "{response}");
    assert!(response.get("result").is_none());
    fixture.cleanup().await;
}

fn chat() -> mash_ingest::Chat {
    let mut chat = super::super::super::reads::tests::chat();
    let messages = chat.messages.inline_mut();
    let mut prompt = messages[0].clone();
    prompt.id = "actual-person-prompt".into();
    prompt.ordinal = 1;
    prompt.created_at = Some(2_000);
    prompt.content = "Explain why the fsync stall appears during indexing.".into();
    messages.push(prompt);
    chat
}

async fn answer(
    app: &App,
    identity: &Identity,
    root: &std::path::Path,
    input: Input,
    signal: Arc<AtomicBool>,
) -> serde_json::Value {
    let response = Request {
        app,
        identity,
        client: None,
        asking: asking().await,
        reports: Some(root),
        deadline: work(&signal).deadline,
        cancelled: signal,
    }
    .run(
        input,
        app.insights_capacity.clone().acquire_owned().await.unwrap(),
    )
    .await
    .unwrap_or_else(|error| panic!("{}", error.1.error.message));
    serde_json::from_slice(&response).unwrap()
}
