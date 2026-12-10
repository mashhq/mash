use super::{RevisionQuery, Selection, SourceQuery, Text, TurnRef, tests::fixture};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytical_dataset_preserves_selection_identity_and_masking() {
    let (store, identity) = fixture().await;
    let allowed = [identity.node_id.clone()];
    sqlx::query("UPDATE mash.message_payloads SET display_content='masked canonical',display_projection='masked dialogue' WHERE group_id=$1 AND id='message-1'")
        .bind(&identity.group_id).execute(&store.pool).await.unwrap();
    let full = store
        .analytics_source(&identity, &allowed, &SourceQuery::default())
        .await
        .unwrap();
    assert_eq!(full.messages.len(), 3);
    assert_eq!(full.messages[1].content, "masked canonical");
    assert_eq!(
        full.messages[1].dialogue_text.as_deref(),
        Some("masked dialogue")
    );
    let initial = full.source_revision.clone();
    let mut request = SourceQuery {
        nodes: None,
        selection: Some(Selection {
            start: Some(1500),
            end: Some(2500),
            ..Selection::default()
        }),
    };
    let dated = store
        .analytics_source(&identity, &allowed, &request)
        .await
        .unwrap();
    assert_eq!(dated.messages.len(), 1);
    assert_eq!(dated.excluded_undated_messages, 1);
    assert_eq!(dated.scope.unwrap().start, Some(1500));
    assert_eq!(dated.source_revision, initial);
    request.selection.as_mut().unwrap().text = Some(Text::User);
    let projected = store
        .analytics_source(&identity, &allowed, &request)
        .await
        .unwrap();
    assert_eq!(projected.messages.len(), 2);
    assert_eq!(projected.messages[0].content, "masked dialogue");
    assert!(projected.messages[0].dialogue_text.is_none());
    assert_eq!(projected.messages[1].created_at, None);
    assert_eq!(projected.excluded_undated_messages, 0);
    assert_eq!(projected.source_revision, initial);
    request.selection = Some(Selection {
        turns: Some(vec![TurnRef {
            source_id: full.sources[0].id.clone(),
            chat_id: "chat".into(),
            turn_id: full.turns[0].id.clone(),
        }]),
        ..Selection::default()
    });
    assert_eq!(
        store
            .analytics_source(&identity, &allowed, &request)
            .await
            .unwrap()
            .messages
            .len(),
        3
    );
    request.selection.as_mut().unwrap().turns.as_mut().unwrap()[0].turn_id = "absent".into();
    let empty = store
        .analytics_source(&identity, &allowed, &request)
        .await
        .unwrap();
    assert!(empty.messages.is_empty() && empty.turns.is_empty());
    request.nodes = Some(vec!["other-machine".into()]);
    assert!(
        store
            .analytics_source(&identity, &allowed, &request)
            .await
            .is_err()
    );
    let catalog = store
        .analytics_catalog(&identity, &allowed, &RevisionQuery::default())
        .await
        .unwrap();
    assert_eq!(catalog.chats.len(), 1);
    assert!(!catalog.truncated);
    // How the chat began reaches the analytical contract as stored.
    assert_eq!(
        catalog.chats[0].started,
        mash_model::chat_start::StartMode::Headless
    );
    assert_eq!(catalog.chats[0].started_via.as_deref(), Some("exec"));
    let revision = store
        .analytics_revision(&identity, &allowed, &RevisionQuery::default())
        .await
        .unwrap();
    assert_eq!(revision.source_revision, initial);
    store.retire(&identity).await.unwrap();
    let empty = store
        .analytics_source(&identity, &allowed, &SourceQuery::default())
        .await
        .unwrap();
    assert!(empty.messages.is_empty() && empty.chats.is_empty());
    assert_ne!(empty.sources[0].id, full.sources[0].id);
    assert_ne!(empty.source_revision, initial);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytical_dataset_scopes_tool_evidence_and_group_identity() {
    let (store, identity) = fixture().await;
    let allowed = [identity.node_id.clone()];
    sqlx::query("INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,tool_name,call_message_id,result_message_id,pairing_status,duration_status,call_execution,result_execution) VALUES($1,$2,'tool','chat','shell','message-0','message-1','paired','measured',$3,$4)")
        .bind(&identity.group_id).bind(&identity.node_id)
        .bind(sqlx::types::Json(serde_json::json!({"duration_ms":100,"duration_source":"provider"})))
        .bind(sqlx::types::Json(serde_json::json!({"duration_ms":200,"duration_source":"provider"})))
        .execute(&store.pool).await.unwrap();
    super::tests::record_tool_endpoints(&store, &identity).await;
    let full = store
        .analytics_source(&identity, &allowed, &SourceQuery::default())
        .await
        .unwrap();
    assert_eq!(full.tool_calls.len(), 1);
    assert_eq!(full.tool_calls[0].duration_ms, Some(200));
    let selected = store
        .analytics_source(
            &identity,
            &allowed,
            &SourceQuery {
                selection: Some(Selection {
                    end: Some(1500),
                    ..Selection::default()
                }),
                ..SourceQuery::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(selected.tool_calls[0].duration_ms, Some(100));
    assert_eq!(
        selected.tool_calls[0].call_message_id.as_deref(),
        Some("message-0")
    );
    assert_eq!(selected.tool_calls[0].result_message_id, None);
    assert_eq!(selected.messages.len(), 1);
    let foreign = crate::shared::server::Identity {
        group_id: "unrelated".into(),
        ..identity.clone()
    };
    let empty = store
        .analytics_source(&foreign, &allowed, &SourceQuery::default())
        .await
        .unwrap();
    assert!(empty.tool_calls.is_empty() && empty.messages.is_empty() && empty.sources.is_empty());
    store.retire(&identity).await.unwrap();
}
