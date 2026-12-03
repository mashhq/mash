use super::*;

fn database(service: &Service, token: &str) -> std::path::PathBuf {
    let identity = &service.identities[&blake3::hash(token.as_bytes())];
    service
        .silver_dir
        .path()
        .join("silver")
        .join(&identity.group_id)
        .join(format!("{}.sqlite3", identity.node_id))
}

#[tokio::test]
async fn analytics_sources_preserve_machine_identity_and_authenticated_group_scope() {
    let service = Service::canonical().await;
    for token in [FIRST, SECOND, OTHER] {
        let storage = crate::storage::Storage::open(&database(&service, token)).unwrap();
        storage.connection.execute_batch("INSERT INTO chats(id,provider,title,source_path) VALUES('chat','codex','Example','/private/history');
            INSERT INTO messages(id,chat_id,ordinal,role,content_packed) VALUES('message','chat',0,'user','hello');").unwrap();
    }
    let response = reqwest::Client::new()
        .get(format!("{}/v1/analytics/source", service.url))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let first = service.get("analytics/source", FIRST).await;
    let second = service.get("analytics/source", SECOND).await;
    let other = service.get("analytics/source", OTHER).await;
    assert_eq!(first, second);
    assert_eq!(first["sources"].as_array().unwrap().len(), 2);
    assert_eq!(first["chats"].as_array().unwrap().len(), 2);
    assert_eq!(first["messages"].as_array().unwrap().len(), 2);
    assert_ne!(
        first["chats"][0]["source_id"],
        first["chats"][1]["source_id"]
    );
    assert_eq!(other["chats"].as_array().unwrap().len(), 1);
    assert!(!first.to_string().contains("/private/history"));

    let storage = crate::storage::Storage::open(&database(&service, FIRST)).unwrap();
    storage
        .connection
        .execute(
            "INSERT INTO tombstones(provider,chat_id,forgotten_at) VALUES('codex','chat',1)",
            [],
        )
        .unwrap();
    let changed = service.get("analytics/source", FIRST).await;
    assert_ne!(first["snapshot_id"], changed["snapshot_id"]);
    assert_eq!(changed["chats"].as_array().unwrap().len(), 1);
    assert_eq!(changed["messages"].as_array().unwrap().len(), 1);
    assert_eq!(other, service.get("analytics/source", OTHER).await);
}
