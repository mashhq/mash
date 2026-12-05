use super::*;

#[tokio::test]
async fn analytics_planned_sources_preserve_group_and_table_boundaries() {
    let service = Service::canonical().await;
    for token in [FIRST, SECOND, OTHER] {
        let storage = crate::storage::Storage::open(&database(&service, token)).unwrap();
        storage.connection.execute_batch("INSERT INTO chats(id,provider,title) VALUES('chat','codex','Example');
            INSERT INTO messages(id,chat_id,ordinal,role,content_packed) VALUES('message','chat',0,'user','hello');").unwrap();
    }
    let plan = json!({"tables":["chats"],"selection":null});
    let unauthorized = reqwest::Client::new()
        .post(format!("{}/v1/analytics/source/planned", service.url))
        .json(&plan)
        .send()
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
    for (token, count) in [(FIRST, 2), (OTHER, 1)] {
        let response = service
            .request("analytics/source/planned", token)
            .json(&plan)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let snapshot: Value = response.json().await.unwrap();
        assert_eq!(snapshot["sources"].as_array().unwrap().len(), count);
        assert_eq!(snapshot["chats"].as_array().unwrap().len(), count);
        assert_eq!(snapshot["messages"], json!([]));
        assert_eq!(snapshot["loaded_tables"], json!(["sources", "chats"]));
    }
    let rejected = service
        .request("analytics/source/planned", FIRST)
        .json(&json!({"tables":["provider_files"]}))
        .send()
        .await
        .unwrap();
    assert!(rejected.status().is_client_error());
}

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

#[tokio::test]
async fn analytics_selected_sources_bind_filters_and_preserve_group_authorization() {
    let service = Service::canonical().await;
    for token in [FIRST, SECOND, OTHER] {
        let storage = crate::storage::Storage::open(&database(&service, token)).unwrap();
        storage.connection.execute_batch("INSERT INTO chats(id,provider,title,project) VALUES('chat','codex','Example','mash');
            INSERT INTO messages(id,chat_id,ordinal,role,content_packed,created_at) VALUES
            ('user','chat',0,'user','hello',100),
            ('assistant','chat',1,'assistant','answer',101),
            ('tool','chat',2,'tool','private output',102);").unwrap();
    }
    let unauthorized = reqwest::Client::new()
        .post(format!("{}/v1/analytics/source", service.url))
        .json(&json!({"text":"user"}))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);
    let full = service.get("analytics/source", FIRST).await;
    let source_id = full["sources"][0]["id"].as_str().unwrap();
    let selection =
        json!({"text":"dialogue", "chats":[{"source_id":source_id,"chat_id":"chat"}], "end":102});
    let selected = service
        .request("analytics/source", FIRST)
        .json(&selection)
        .send()
        .await
        .unwrap();
    assert_eq!(selected.status(), StatusCode::OK);
    let selected: Value = selected.json().await.unwrap();
    assert_eq!(selected["sources"].as_array().unwrap().len(), 2);
    assert_eq!(selected["chats"].as_array().unwrap().len(), 2);
    assert_eq!(selected["messages"].as_array().unwrap().len(), 2);
    for message in selected["messages"].as_array().unwrap() {
        assert_eq!(message["source_id"], source_id);
        assert_ne!(message["role"], "tool");
    }
    let outside = service
        .request("analytics/source", OTHER)
        .json(&selection)
        .send()
        .await
        .unwrap();
    assert_eq!(outside.status(), StatusCode::OK);
    let outside: Value = outside.json().await.unwrap();
    assert_eq!(outside["messages"], json!([]));
    assert_eq!(outside["sources"].as_array().unwrap().len(), 1);
    let scoped_request =
        json!({"chats":[{"source_id":source_id,"chat_id":"chat"}], "start":101, "end":103});
    let scoped = service
        .request("analytics/source/scoped", FIRST)
        .json(&scoped_request)
        .send()
        .await
        .unwrap();
    assert_eq!(scoped.status(), StatusCode::OK);
    let scoped: Value = scoped.json().await.unwrap();
    assert_eq!(scoped["chats"].as_array().unwrap().len(), 1);
    assert_eq!(scoped["messages"].as_array().unwrap().len(), 2);
    assert!(
        scoped["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["role"] == "tool")
    );
    assert_eq!(scoped["scope"]["start"], 101);
    let outside = service
        .request("analytics/source/scoped", OTHER)
        .json(&scoped_request)
        .send()
        .await
        .unwrap();
    assert_eq!(outside.status(), StatusCode::OK);
    let outside: Value = outside.json().await.unwrap();
    assert_eq!(outside["messages"], json!([]));
    assert_eq!(outside["chats"], json!([]));
    for invalid in [
        json!({"text":"tool"}),
        json!({"sql":"DROP TABLE chats"}),
        json!({"chats":[], "turns":[]}),
    ] {
        let response = service
            .request("analytics/source", FIRST)
            .json(&invalid)
            .send()
            .await
            .unwrap();
        assert!(response.status().is_client_error());
    }
}
