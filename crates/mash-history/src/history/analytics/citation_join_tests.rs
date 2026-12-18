//! A timeline attaches chat titles and dates to chapter-note citations (#447).
//! The join must keep source identity and selection when its plan is changed.
use super::{QueryScope, Scalar, tests};
use crate::{history::HistoryStore, shared::server::Identity};

const TIMELINE: &str = "SELECT c.id AS chat_id,c.title,n.chapter,n.statement,
    n.message_id,m.created_at,n.cited_by,n.node
    FROM chapter_notes n
    JOIN chats c ON c.source_id=n.source_id AND c.id=n.chat_id
    JOIN messages m ON m.source_id=n.source_id AND m.id=n.message_id
    WHERE n.kind='sentence' AND n.status='ok' ORDER BY m.created_at,n.node";

const MATERIALIZED: &str = "WITH note_message_rows AS MATERIALIZED (
    SELECT n.source_id,n.chat_id,n.chapter,n.statement,n.message_id,
           m.created_at,n.cited_by,n.node
    FROM chapter_notes n JOIN messages m
      ON m.source_id=n.source_id AND m.id=n.message_id
    WHERE n.kind='sentence' AND n.status='ok')
    SELECT c.id AS chat_id,c.title,n.chapter,n.statement,n.message_id,
           n.created_at,n.cited_by,n.node
    FROM note_message_rows n JOIN chats c
      ON c.source_id=n.source_id AND c.id=n.chat_id ORDER BY n.created_at,n.node";

async fn notes(store: &HistoryStore, identity: &Identity) {
    let mut transaction = store.write(identity).await.unwrap();
    sqlx::query(
        "INSERT INTO mash.chapter_notes
            (group_id,node_id,chat_id,message_id,last_ordinal,messages,
             annotator_version,model,prompt_digest,status,written_at)
         VALUES($1,$2,'chat','message-0',2,3,2,'fixture',repeat('a',64),'ok',3000)",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO mash.chapter_note_items
            (group_id,node_id,chat_id,message_id,annotator_version,model,
             ordinal,kind,statement,cited,cited_by,quote)
         SELECT $1,$2,'chat','message-0',2,'fixture',i,'sentence',
                'Note ' || i,'message-' || i,'person','Question ' || i
         FROM generate_series(0,2) i",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&mut *transaction)
    .await
    .unwrap();
    transaction.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_analytics_note_citation_timeline_preserves_scope_and_rows() {
    let (store, identity) = tests::fixture().await;
    let peer = Identity {
        node_id: "peer".into(),
        ..identity.clone()
    };
    let foreign = Identity {
        group_id: crate::history::token().unwrap(),
        ..peer.clone()
    };
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let messages = store.chat_messages(&identity, "chat").await.unwrap();
    for target in [&peer, &foreign] {
        store.admit(target).await.unwrap();
        let mut transaction = store.write(target).await.unwrap();
        crate::history::replace_chat(&mut transaction, target, &chat, &messages)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
    }
    for target in [&identity, &peer, &foreign] {
        notes(&store, target).await;
    }
    let allowed = [identity.node_id.clone(), peer.node_id.clone()];
    let mut request = tests::query(TIMELINE);
    request.selection = Some(QueryScope {
        start: Some(1000),
        end: Some(2001),
        exclude_subagents: true,
        ..Default::default()
    });
    let result = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert!(!result.truncated);
    // Both machines reuse the chat/message IDs. Neither the other group nor
    // the undated citation belongs to this answer; a source-blind join doubles it.
    assert_eq!(result.rows.len(), 4);
    assert_eq!(result.provenance.coverage[0].chats, 2);
    for (row, (note, node)) in result.rows.iter().zip([
        ("Note 0", identity.node_id.as_str()),
        ("Note 0", "peer"),
        ("Note 1", identity.node_id.as_str()),
        ("Note 1", "peer"),
    ]) {
        assert_eq!(row[1], Scalar::Text("Postgres analysis".into()));
        assert_eq!(row[3], Scalar::Text(note.into()));
        assert_eq!(row[7], Scalar::Text(node.into()));
    }
    request.sql = MATERIALIZED.into();
    let materialized = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert_eq!(materialized.rows, result.rows);
    request.sql = TIMELINE.into();
    request.nodes = Some(vec![peer.node_id.clone()]);
    request.selection.as_mut().unwrap().start = Some(1500);
    let narrow = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert_eq!(narrow.rows, vec![result.rows[3].clone()]);
    for target in [&identity, &peer, &foreign] {
        store.retire(target).await.unwrap();
    }
}
