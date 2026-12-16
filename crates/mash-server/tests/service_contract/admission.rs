//! Admission capacity applies to mutations while read-only requests remain usable.
use super::*;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn http_busy_mutations_leave_authenticated_history_reads_available() {
    let directory = tempfile::tempdir().unwrap();
    let service = mash_server::test_support::Service::start(directory.path()).await;
    let token = std::env::var("MASH_TEST_API_TOKEN").unwrap();
    let permit = service
        .mutations
        .clone()
        .acquire_many_owned(4)
        .await
        .unwrap();
    let waiting = service
        .waiters
        .acquire_many(u32::try_from(service.waiters.available_permits()).unwrap())
        .await
        .unwrap();
    let client = mash_server::test_support::client();
    let upload = Upload::new(
        "busy-fixture".into(),
        1,
        Command::StartScan {
            scan: "scan".into(),
            provider: mash_model::provider::Provider::Codex,
            interpretation_version: mash_ingest::certificate::interpretation_version(
                mash_model::provider::Provider::Codex,
            ),
            authoritative: false,
            cutoff_modified_ns: None,
            selection: mash_ingest::ingestion::Selection::Everything,
        },
    )
    .unwrap();
    let response = client
        .post(format!("{}/v1/ingestion", service.url))
        .bearer_auth(&token)
        .json(&upload)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let error: mash_model::AppError = response.json().await.unwrap();
    assert!(error.error.retryable);
    assert!(error.error.message.contains("mutation capacity"));
    let invalid = client
        .post(format!("{}/v1/ingestion", service.url))
        .bearer_auth("invalid")
        .json(&upload)
        .send()
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::UNAUTHORIZED);
    let freshness = client
        .get(format!("{}/v1/freshness", service.url))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(freshness.status(), StatusCode::OK);
    let value: mash_protocol::shared::Freshness = freshness.json().await.unwrap();
    assert_eq!(
        serde_json::to_value(value).unwrap()["group_id"],
        service.identity.group_id
    );
    let chats = client
        .post(format!("{}/v1/chats", service.url))
        .bearer_auth(&token)
        .json(&mash_storage::chat_catalog::Request::default())
        .send()
        .await
        .unwrap();
    assert_eq!(chats.status(), StatusCode::OK);
    let page: mash_storage::chat_catalog::Page = chats.json().await.unwrap();
    assert_eq!(page.chats.len(), 0);
    drop(waiting);
    drop(permit);
    assert_eq!(service.mutations.available_permits(), 4);
    let response = client
        .post(format!("{}/v1/ingestion", service.url))
        .bearer_auth(&token)
        .json(&upload)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let receipt: mash_ingest::ingestion::Receipt = response.json().await.unwrap();
    upload.verify_receipt(&receipt).unwrap();
    service.cleanup().await;
}
