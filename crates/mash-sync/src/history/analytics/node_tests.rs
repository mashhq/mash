use super::{
    ChatRef, QueryScope, Scalar, TurnRef, schema,
    tests::{fixture, query},
};
use crate::{history::replace_chat, shared::server::Identity};

const CHAT_COLUMNS: &str = "source_id,id,agent,title,project,repository,started_at,updated_at,is_subagent,node,started,started_via,project_key,project_name";
const MESSAGE_COLUMNS: &str = "source_id,id,chat_id,turn_id,ordinal,role,content,dialogue_text,created_at,model_id,requested_model_id,dialogue_characters,has_dialogue,node,origin,content_fingerprint,context_parent";
const AGGREGATE: &str = "SELECT c.agent,m.node,count(*) AS prompts FROM messages m JOIN chats c ON(c.source_id,c.id)=(m.source_id,m.chat_id) WHERE m.role='user' AND m.has_dialogue GROUP BY c.agent,m.node ORDER BY m.node";

#[test]
fn analytics_catalogue_appends_text_node_without_reordering_existing_columns() {
    let catalogue = schema();
    assert_eq!(catalogue.format_version, 1);
    for (name, expected) in [("chats", CHAT_COLUMNS), ("messages", MESSAGE_COLUMNS)] {
        let table = catalogue
            .tables
            .iter()
            .find(|table| table.name == name)
            .unwrap();
        let names = table
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, expected.split(',').collect::<Vec<_>>());
        assert_eq!(table.columns.last().unwrap().kind, "TEXT");
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
#[expect(
    clippy::too_many_lines,
    reason = "one scoped query contract across colliding machine identities"
)]
async fn postgres_analytics_node_columns_preserve_identity_and_scoped_aggregates() {
    let (store, identity) = fixture().await;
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
        replace_chat(&mut transaction, target, &chat, &messages)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
    }
    let allowed = [identity.node_id.clone(), peer.node_id.clone()];
    let mut request = query(AGGREGATE);
    let all = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert_eq!(
        all.rows,
        vec![
            vec![
                Scalar::Text("opencode".into()),
                Scalar::Text(identity.node_id.clone()),
                Scalar::Integer(3)
            ],
            vec![
                Scalar::Text("opencode".into()),
                Scalar::Text(peer.node_id.clone()),
                Scalar::Integer(3)
            ],
        ]
    );
    assert_eq!(all.columns[1].name, "node");
    assert_eq!(all.columns[1].kind, "TEXT");
    assert_eq!(all.provenance.sources.len(), 2);
    assert_ne!(all.provenance.sources[0].id, all.provenance.sources[1].id);
    let peer_source = all
        .provenance
        .sources
        .iter()
        .find(|source| source.node == peer.node_id)
        .unwrap()
        .id
        .clone();
    let legacy = store.analyze(&identity, &allowed, &query(
        "SELECT c.agent,s.node,count(*) AS prompts FROM messages m JOIN chats c ON(c.source_id,c.id)=(m.source_id,m.chat_id) JOIN sources s ON s.id=m.source_id WHERE m.role='user' AND m.has_dialogue GROUP BY c.agent,s.node ORDER BY s.node"
    )).await.unwrap();
    assert_eq!(all.rows, legacy.rows);
    assert_eq!(
        all.provenance.source_revision,
        legacy.provenance.source_revision
    );
    assert_eq!(all.warnings, legacy.warnings);
    for (table, expected) in [("chats", CHAT_COLUMNS), ("messages", MESSAGE_COLUMNS)] {
        let result = store
            .analyze(
                &identity,
                &allowed,
                &query(&format!("SELECT * FROM {table} LIMIT 0")),
            )
            .await
            .unwrap();
        assert_eq!(
            result
                .columns
                .iter()
                .map(|column| column.name.as_str())
                .collect::<Vec<_>>(),
            expected.split(',').collect::<Vec<_>>()
        );
        assert_eq!(result.columns.last().unwrap().kind, "TEXT");
    }
    let chat_nodes = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT node,count(*) FROM chats GROUP BY node ORDER BY node"),
        )
        .await
        .unwrap();
    assert_eq!(
        chat_nodes.rows,
        vec![
            vec![Scalar::Text(identity.node_id.clone()), Scalar::Integer(1)],
            vec![Scalar::Text(peer.node_id.clone()), Scalar::Integer(1)],
        ]
    );
    request.selection = Some(QueryScope {
        start: Some(1500),
        end: Some(2500),
        ..QueryScope::default()
    });
    let dated = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert_eq!(
        dated
            .rows
            .iter()
            .map(|row| row[2].clone())
            .collect::<Vec<_>>(),
        vec![Scalar::Integer(1), Scalar::Integer(1)]
    );
    assert_eq!(dated.provenance.excluded_undated_messages, 2);
    assert_eq!(
        dated.provenance.source_revision,
        all.provenance.source_revision
    );
    request.selection.as_mut().unwrap().chats = Some(vec![ChatRef {
        source_id: peer_source.clone(),
        chat_id: "chat".into(),
    }]);
    let selected = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert_eq!(
        selected.rows,
        vec![vec![
            Scalar::Text("opencode".into()),
            Scalar::Text(peer.node_id.clone()),
            Scalar::Integer(1)
        ]]
    );
    assert_eq!(selected.provenance.excluded_undated_messages, 1);
    let turns = store
        .analyze(
            &identity,
            &allowed,
            &query(
                "SELECT source_id,turn_id,node FROM messages WHERE id='message-1' ORDER BY node",
            ),
        )
        .await
        .unwrap();
    let Scalar::Text(turn_id) = &turns.rows[1][1] else {
        panic!("canonical message needs a turn")
    };
    assert_eq!(turns.rows[1][0], Scalar::Text(peer_source.clone()));
    assert_eq!(turns.rows[1][2], Scalar::Text(peer.node_id.clone()));
    let scope = request.selection.as_mut().unwrap();
    scope.chats = None;
    scope.turns = Some(vec![TurnRef {
        source_id: peer_source,
        chat_id: "chat".into(),
        turn_id: turn_id.clone(),
    }]);
    assert_eq!(
        store
            .analyze(&identity, &allowed, &request)
            .await
            .unwrap()
            .rows,
        selected.rows
    );
    request.nodes = Some(vec![identity.node_id.clone()]);
    assert_eq!(
        store
            .analyze(&identity, &allowed, &request)
            .await
            .unwrap()
            .rows,
        Vec::<Vec<Scalar>>::new()
    );
    request.nodes = Some(vec!["unauthorized".into()]);
    assert!(store.analyze(&identity, &allowed, &request).await.is_err());
    for target in [&identity, &peer, &foreign] {
        store.retire(target).await.unwrap();
    }
}
