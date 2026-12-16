use super::*;
use mash_silver::enrichment::{
    Boundary, Evidence, Origin, SourceField, TimestampOrigin, Timestamps, VERSION,
};

fn evidence() -> Evidence {
    Evidence {
        version: VERSION,
        title: Some(Origin::FirstVisibleUserMessage {
            message_id: "prompt".into(),
            rule_version: VERSION,
        }),
        project: Some(Origin::SourceMetadata {
            field: SourceField::Cwd,
        }),
        repository: None,
        timestamps: Some(Timestamps {
            created_at: Some(TimestampOrigin::MessageBoundary {
                message_id: "prompt".into(),
                selection: Boundary::Minimum,
                rule_version: VERSION,
            }),
            updated_at: Some(TimestampOrigin::MessageBoundary {
                message_id: "prompt".into(),
                selection: Boundary::Maximum,
                rule_version: VERSION,
            }),
        }),
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_history_metadata_parentage_and_enrichment_survive_reopen() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let store = HistoryStore::open(&url).await.unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "metadata".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut parent = chat();
    parent.project = Some("/work/project".into());
    parent.enrichment = Some(evidence());
    let mut child = chat();
    child.id = "child".into();
    child.subagent = Some(mash_silver::subagent::Subagent {
        parent_chat_id: Some("chat".into()),
        label: Some("Inspect parser".into()),
        role: Some("explorer".into()),
        depth: Some(1),
        finished: Some(true),
        spawn_call_id: Some("spawn-1".into()),
    });
    let mut child_message = message("child-prompt", 0, Role::User);
    child_message.chat_id = child.id.clone();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(
        &mut transaction,
        &identity,
        &parent,
        &[message("prompt", 0, Role::User)],
    )
    .await
    .unwrap();
    replace_chat(
        &mut transaction,
        &identity,
        &child,
        &[child_message.clone()],
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE mash.chats SET ssh_copy=true WHERE group_id=$1 AND node_id=$2 AND id='child'",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&mut *transaction)
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    store.pool.close().await;
    let reopened = HistoryStore::open(&url).await.unwrap();
    let catalog = reopened.catalog(&identity).await.unwrap();
    let parent_row = catalog.iter().find(|row| row.chat_id == "chat").unwrap();
    assert_eq!(parent_row.subagents, 1);
    assert_eq!(parent_row.metadata.enrichment, parent.enrichment);
    let child_row = catalog.iter().find(|row| row.chat_id == "child").unwrap();
    let marker = child_row.metadata.subagent.as_ref().unwrap();
    assert_eq!(marker.parent_chat_id.as_deref(), Some("chat"));
    assert_eq!(marker.parent_title, parent.title);
    assert_eq!(marker.spawn_call_id.as_deref(), Some("spawn-1"));
    assert!(child_row.metadata.ssh_copy);
    let facts = reopened
        .search_facts(&identity, &["child-prompt".into()])
        .await
        .unwrap();
    assert_eq!(
        facts["child-prompt"]
            .chat
            .metadata
            .subagent
            .as_ref()
            .unwrap()
            .parent_title,
        parent.title
    );
    assert!(facts["child-prompt"].chat.metadata.ssh_copy);
    let mut invalid = child.clone();
    invalid.subagent.as_mut().unwrap().parent_chat_id = Some("child".into());
    let mut transaction = reopened.write(&identity).await.unwrap();
    assert!(
        replace_chat(&mut transaction, &identity, &invalid, &[child_message])
            .await
            .is_err()
    );
    transaction.rollback().await.unwrap();
    assert_eq!(reopened.catalog(&identity).await.unwrap().len(), 2);
    reopened.retire(&identity).await.unwrap();
}
