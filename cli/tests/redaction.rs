use super::service::Fixture;
use mash_model::{provider::Provider, redaction::Policy};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cli_masks_archived_credentials_without_changing_provider_history() {
    cli_output_redaction(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn output_redaction_can_be_turned_off_in_configuration() {
    cli_output_redaction(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_spans_never_reach_history_or_its_search_index() {
    let fixture = Fixture::with_response_redaction(Policy::new(false)).await;
    let source = configure(&fixture, false);
    let body = r#"{"type":"user","sessionId":"session","uuid":"message","message":{"role":"user","content":"privateneedle <private>elmstreetaddress</private> after"}}"#;
    std::fs::write(&source, format!("{body}\n")).unwrap();
    for _ in 0..2 {
        fixture.json(&["index"]);
    }
    let history = fixture.service.store.history();
    let chats = history.chats(&fixture.service.identity).await.unwrap();
    assert_eq!(chats.len(), 1);
    let messages = history
        .chat_messages(&fixture.service.identity, &chats[0].id)
        .await
        .unwrap();
    let stored = serde_json::to_string(&(chats, messages)).unwrap();
    assert!(!stored.contains("elmstreetaddress"), "{stored}");
    // The portable archive includes retained source contributions as well as messages.
    let archive = fixture.path().join("archive");
    fixture.json(&["export", archive.to_str().unwrap()]);
    for entry in std::fs::read_dir(archive).unwrap() {
        let contents = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!contents.contains("elmstreetaddress"));
    }
    let found = fixture.json(&["search", "privateneedle"]);
    assert!(
        found
            .to_string()
            .contains("<private>[PRIVATE]</private> after"),
        "{found}"
    );
    let hidden = fixture.json(&["search", "elmstreetaddress"]);
    assert_eq!(
        hidden["results"].as_array().map(Vec::len),
        Some(0),
        "{hidden}"
    );
    assert_eq!(
        std::fs::read_to_string(source).unwrap(),
        format!("{body}\n")
    );
    fixture.cleanup().await;
}

fn configure(fixture: &Fixture, output: bool) -> std::path::PathBuf {
    let chats = fixture.path().join("chats");
    std::fs::create_dir(&chats).unwrap();
    fixture.provider(Provider::ClaudeCode, &chats);
    fixture.configure(|configuration| {
        configuration.insert(
            "redaction".into(),
            toml::Value::try_from(toml::toml! {
                output = (output)
                publication = false
            })
            .unwrap(),
        );
    });
    chats.join("session.jsonl")
}

async fn cli_output_redaction(masked: bool) {
    let fixture = Fixture::with_response_redaction(Policy::new(false)).await;
    let source = configure(&fixture, masked);
    let body = r#"{"type":"user","sessionId":"session","uuid":"message","message":{"role":"user","content":"credentialneedle password=\"hunter2\" Authorization: Bearer opaque-session-value"}}"#;
    std::fs::write(&source, format!("{body}\n")).unwrap();
    fixture.json(&["index"]);
    let history = fixture.service.store.history();
    let chats = history.chats(&fixture.service.identity).await.unwrap();
    let messages = history
        .chat_messages(&fixture.service.identity, &chats[0].id)
        .await
        .unwrap();
    let message_id = &messages[0].id;
    for args in [
        vec!["view", message_id],
        vec!["list-chats"],
        vec!["search", "credentialneedle"],
        vec!["search", "credentialneedle", "--unit", "messages"],
    ] {
        let value = fixture.json(&args);
        let output = value.to_string();
        if masked {
            assert!(
                !output.contains("hunter2") && !output.contains("opaque-session-value"),
                "{output}"
            );
            assert!(
                output.contains("REDACTED_SECRET") || output.contains("*****"),
                "{output}"
            );
        } else if args[0] != "list-chats" {
            assert!(output.contains("hunter2"), "{output}");
            assert!(!output.contains("REDACTED_SECRET"), "{output}");
        }
    }
    assert_eq!(
        std::fs::read_to_string(source).unwrap(),
        format!("{body}\n")
    );
    assert!(messages[0].content.contains("hunter2"));
    fixture.cleanup().await;
}
