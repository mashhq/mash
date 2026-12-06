use super::*;
use crate::views::qdrant::ownership::{Owner, owner_id};

#[tokio::test]
async fn qdrant_owner_updates_preserve_the_service_shape_and_reject_incompatible_markers() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let group = &fixture.identity.group_id;
    let state = collection(group, true);
    let owner = Owner::server(group, Some("first-host".into()));
    fixture.store.record_owner(group, &owner).await.unwrap();
    let owner = Owner::server(group, Some("second-host".into()));
    fixture.store.record_owner(group, &owner).await.unwrap();
    let expected = serde_json::json!({
        "kind": "owner", "owner": "server", "group": group, "host": "second-host"
    });
    let points = fixture
        .store
        .api
        .retrieve::<serde_json::Value>(&state, &[owner_id()])
        .await
        .unwrap();
    assert_eq!(points[0].payload, expected);

    for payload in [
        serde_json::json!({"kind":"owner","owner":"local","database":"/old/index.sqlite3"}),
        serde_json::json!({"kind":"owner","owner":"unknown","group":group}),
        serde_json::json!({"kind":"owner","owner":"server","group":"another-group"}),
        serde_json::json!({"kind":"owner","owner":"server","group":group,"future":true}),
    ] {
        fixture
            .store
            .api
            .upsert(
                &state,
                &api::Upsert {
                    points: vec![api::Point {
                        id: owner_id(),
                        vector: api::Vectors::default(),
                        payload: &payload,
                    }],
                },
            )
            .await
            .unwrap();
        let error = fixture.store.record_owner(group, &owner).await.unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::Configuration);
        let points = fixture
            .store
            .api
            .retrieve::<serde_json::Value>(&state, &[owner_id()])
            .await
            .unwrap();
        assert_eq!(points[0].payload, payload);
    }
    fixture.cleanup().await;
}
