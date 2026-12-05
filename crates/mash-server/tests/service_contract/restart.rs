//! Process and database restart guarantees over owned persisted backend storage.
use super::*;
mod containers;
use containers::Databases;
use serde_json::{Value, json};

async fn verify(service: &Service) -> (Value, Value) {
    let window = service.chat(SECOND, 0, 100).await;
    assert_eq!(window.messages.len(), 3);
    assert_eq!(window.messages[0].id, "question");
    assert_eq!(window.messages[2].content, "Show its final message.");
    let outsiders = service.chat(OTHER, 0, 100).await;
    assert!(outsiders.messages.is_empty());
    let found: protocol::Candidates = service.json("search", SECOND, &json!({
        "query":"complete history", "intent":"exact-mention", "unit":"messages", "exclude_self":false
    })).await;
    assert_eq!(found.lexical.len(), 1);
    assert_eq!(found.lexical[0].id, "question");
    let freshness: Value = service
        .get("freshness", FIRST)
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(freshness["nodes"][0]["lexical_current"], true);
    (
        serde_json::to_value(window).unwrap(),
        freshness["nodes"][0]["silver_revision"].clone(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires Docker with preloaded PostgreSQL/Qdrant images and current MASH_TEST_SERVER_BINARY"]
async fn service_owned_databases_preserve_acknowledgements_after_restart_and_kill() {
    let databases = Databases::start().await;
    let mut service = Service::isolated(databases.endpoints());
    super::ingestion::seed(&service).await;
    let finish = super::ingestion::upload(
        5,
        Command::FinishScan {
            scan: "scan".into(),
            complete: true,
        },
    );
    let receipt = service.upload(FIRST, &finish).await;
    let baseline = verify(&service).await;
    for crash in [false, true] {
        service.stop();
        databases.restart(crash).await;
        service.resume(databases.endpoints(), false);
        assert_eq!(verify(&service).await, baseline);
        assert_eq!(service.upload(FIRST, &finish).await, receipt);
        let changed = super::ingestion::upload(
            5,
            Command::FinishScan {
                scan: "scan".into(),
                complete: false,
            },
        );
        let response = service.post("ingestion", FIRST, &changed).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(response.text().await.unwrap().contains("retry differs"));
        service.restart();
        assert_eq!(verify(&service).await, baseline);
    }
    service.stop();
    let backup = databases.backup(service.group()).await;
    databases.restore(backup).await;
    service.resume(databases.endpoints(), false);
    assert_eq!(verify(&service).await, baseline);
    assert_eq!(service.upload(FIRST, &finish).await, receipt);
    service.stop();
    databases.lose_views(service.group()).await;
    service.resume(databases.endpoints(), false);
    let retained = service.chat(SECOND, 0, 100).await;
    assert_eq!(serde_json::to_value(retained).unwrap(), baseline.0);
    let freshness: Value = service
        .get("freshness", FIRST)
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(freshness["nodes"][0]["lexical_current"], false);
    service.stop();
    service.resume(databases.endpoints(), true);
    assert_eq!(verify(&service).await, baseline);
    assert_eq!(service.upload(FIRST, &finish).await, receipt);
    let forgotten: protocol::ForgetResult = service
        .json(
            "forget",
            FIRST,
            &protocol::Forget {
                id: "conversation".into(),
                node_id: None,
            },
        )
        .await;
    assert!(forgotten.forgotten);
    service.stop();
    databases.restart(true).await;
    service.resume(databases.endpoints(), false);
    assert_eq!(service.upload(FIRST, &finish).await, receipt);
    assert!(service.chat(SECOND, 0, 100).await.messages.is_empty());
    let same: protocol::ForgetResult = service
        .json(
            "forget",
            FIRST,
            &protocol::Forget {
                id: "conversation".into(),
                node_id: None,
            },
        )
        .await;
    assert_eq!(same.id, forgotten.id);
    assert_eq!(same.forgotten, forgotten.forgotten);
    assert_eq!(same.revision, forgotten.revision);
    service.stop();
}
