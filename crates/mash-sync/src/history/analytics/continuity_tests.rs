//! Canonical analytics guarantees retained from the retired SQLite reader.
use super::{ChatRef, Selection, SourceQuery, Text, tests::fixture};
use crate::{
    history::tests::{chat, message},
    records,
    role::Role,
};

mod tools;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_analytics_memories_require_all_current_evidence_even_outside_selection() {
    let (store, identity) = fixture().await;
    let allowed = [identity.node_id.clone()];
    let mutation = records::Mutation {
        operation_id: "remember".into(),
        change: records::Change::Create {
            scope: records::Scope::Personal,
            body: records::Body {
                statement: "Keep evidence current".into(),
                rationale: String::new(),
                review: records::Review::Established,
                details: records::Details::Note {
                    state: records::NoteState::Active,
                },
                effective_at: None,
                recorded_by: "fixture".into(),
                icon: None,
            },
            evidence: [0, 1]
                .into_iter()
                .map(|index| records::Citation {
                    message_id: format!("message-{index}"),
                    session_id: None,
                    quote: format!("Question {index}"),
                    purpose: records::EvidenceUse::Endorsement,
                    expected_fingerprint: None,
                })
                .collect(),
            on_duplicate: records::DuplicatePolicy::Report,
        },
    };
    let receipt = store.mutate_record(&identity, &mutation).await.unwrap();
    let selected = SourceQuery {
        selection: Some(Selection {
            end: Some(1500),
            ..Selection::default()
        }),
        ..SourceQuery::default()
    };
    let before = store
        .analytics_source(&identity, &allowed, &selected)
        .await
        .unwrap();
    assert_eq!(before.memories.len(), 1);
    assert_eq!(before.memories[0].id, receipt.record_id);
    assert_eq!(before.evidence.len(), 1);
    assert_eq!(before.evidence[0].message_id, "message-0");
    assert_eq!(before.evidence[0].source_id, before.messages[0].source_id);
    // A text selection, as Themes asks for, keeps the same memory and evidence.
    let text = SourceQuery {
        selection: Some(Selection {
            end: Some(1500),
            text: Some(Text::User),
            ..Selection::default()
        }),
        ..SourceQuery::default()
    };
    let themed = store
        .analytics_source(&identity, &allowed, &text)
        .await
        .unwrap();
    assert_eq!(
        themed.memories.iter().map(|m| &m.id).collect::<Vec<_>>(),
        [&receipt.record_id]
    );
    assert_eq!(
        themed
            .evidence
            .iter()
            .map(|e| e.message_id.as_str())
            .collect::<Vec<_>>(),
        ["message-0"]
    );
    for (content, role, quote) in [
        ("Changed content", "user", "Question 1"),
        ("Question 1", "assistant", "Question 1"),
        ("Question 1", "user", "absent quote"),
    ] {
        // The second citation is outside this selection. Every current memory
        // still needs all its retained evidence to remain valid.
        let mut transaction = store.write(&identity).await.unwrap();
        sqlx::query("WITH metadata AS (UPDATE mash.messages SET content_fingerprint=$4,role=$5 WHERE group_id=$1 AND node_id=$2 AND id='message-1' RETURNING group_id,node_id,id) UPDATE mash.message_payloads p SET content=$3 FROM metadata m WHERE (p.group_id,p.node_id,p.id)=(m.group_id,m.node_id,m.id)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(content.as_bytes()).bind(blake3::hash(content.as_bytes()).to_hex().to_string()).bind(role).execute(&mut *transaction).await.unwrap();
        sqlx::query("UPDATE mash.record_evidence SET quote=$3 WHERE group_id=$1 AND node_id=$2 AND message_id='message-1'")
            .bind(&identity.group_id).bind(&identity.node_id).bind(quote.as_bytes()).execute(&mut *transaction).await.unwrap();
        sqlx::query(
            "UPDATE mash.machines SET revision=revision+1 WHERE group_id=$1 AND node_id=$2",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&mut *transaction)
        .await
        .unwrap();
        transaction.commit().await.unwrap();
        let stale = store
            .analytics_source(&identity, &allowed, &selected)
            .await
            .unwrap();
        assert!(stale.memories.is_empty() && stale.evidence.is_empty());
        assert_ne!(stale.source_revision, before.source_revision);
    }
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_analytics_metadata_intersections_keep_machine_identity_and_masked_labels() {
    let (store, identity) = fixture().await;
    let second = crate::shared::server::Identity {
        node_id: "second".into(),
        ..identity.clone()
    };
    let foreign = crate::shared::server::Identity {
        group_id: crate::history::token().unwrap(),
        ..second.clone()
    };
    for target in [&identity, &second, &foreign] {
        populate_metadata(&store, target).await;
    }
    let allowed = [identity.node_id.clone(), second.node_id.clone()];
    let all = store
        .analytics_source(&identity, &allowed, &SourceQuery::default())
        .await
        .unwrap();
    assert_eq!((all.chats.len(), all.messages.len()), (2, 8));
    let source = all
        .sources
        .iter()
        .find(|source| source.node == identity.node_id)
        .unwrap()
        .id
        .clone();
    let project = all.chats[0].project.clone().unwrap();
    assert!(!project.contains("opaqueValue42"));
    let mut request = SourceQuery {
        selection: Some(Selection {
            sources: Some(vec![source.clone()]),
            chats: Some(vec![ChatRef {
                source_id: source.clone(),
                chat_id: "chat".into(),
            }]),
            projects: Some(vec![project]),
            agents: Some(vec![crate::provider::Provider::Codex]),
            start: Some(1000),
            end: Some(3000),
            exclude_subagents: true,
            ..Selection::default()
        }),
        ..SourceQuery::default()
    };
    let selected = store
        .analytics_source(&identity, &allowed, &request)
        .await
        .unwrap();
    assert_eq!(
        selected
            .messages
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        ["same-message", "reply", "output"]
    );
    assert!(selected.messages.iter().all(|row| row.source_id == source));
    assert_eq!(selected.excluded_undated_messages, 1);
    assert_eq!(
        (selected.chats[0].started_at, selected.chats[0].updated_at),
        (Some(1), Some(9000))
    );
    assert_eq!(selected.messages[1].model_id.as_deref(), Some("observed"));
    assert_eq!(
        selected.messages[1].requested_model_id.as_deref(),
        Some("requested")
    );
    assert!(!selected.messages[0].content.contains("opaqueValue42"));
    request.selection.as_mut().unwrap().text = Some(Text::Dialogue);
    let dialogue = store
        .analytics_source(&identity, &allowed, &request)
        .await
        .unwrap();
    assert_eq!(
        dialogue
            .messages
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        ["same-message", "reply", "unknown"]
    );
    request.selection.as_mut().unwrap().chats.as_mut().unwrap()[0].source_id =
        "foreign-source".into();
    assert!(
        store
            .analytics_source(&identity, &allowed, &request)
            .await
            .unwrap()
            .messages
            .is_empty()
    );
    for target in [&identity, &second, &foreign] {
        store.retire(target).await.unwrap();
    }
}

async fn populate_metadata(
    store: &crate::history::HistoryStore,
    identity: &crate::shared::server::Identity,
) {
    store.admit(identity).await.unwrap();
    let mut row = chat();
    row.project = Some("password=opaqueValue42".into());
    row.created_at = Some(1);
    row.updated_at = Some(9000);
    if identity.node_id == "second" {
        row.subagent = Some(crate::silver::subagent::Subagent {
            role: Some("worker".into()),
            ..Default::default()
        });
    }
    let mut prompt = message("same-message", 0, Role::User);
    prompt.content = "password=opaqueValue42".into();
    prompt.projection.clone_from(&prompt.content);
    prompt.created_at = Some(1000);
    let mut reply = message("reply", 1, Role::Assistant);
    reply.created_at = Some(2000);
    reply.tools.model = Some(crate::tools::ModelAttribution {
        observed: Some("observed".into()),
        requested: Some("requested".into()),
    });
    let mut output = message("output", 2, Role::Tool);
    output.projection = String::new();
    output.created_at = Some(2500);
    let mut unknown = message("unknown", 3, Role::User);
    unknown.created_at = None;
    let mut transaction = store.write(identity).await.unwrap();
    crate::history::replace_chat(
        &mut transaction,
        identity,
        &row,
        &[prompt, reply, output, unknown],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
}
