use super::{ChatRef, QueryScope, Scalar, TurnRef, tests::fixture, tests::query};
use crate::{history::replace_chat, provider::Provider, role::Role, shared::server::Identity};
use std::collections::BTreeSet;

fn keys(pairs: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    pairs
        .iter()
        .map(|(source, turn)| ((*source).into(), (*turn).into()))
        .collect()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
#[expect(
    clippy::too_many_lines,
    reason = "one turn membership matrix with source-qualified fixture identities"
)]
async fn postgres_analytics_turn_membership_preserves_metadata_dates_and_empty_scope() {
    let (store, identity) = fixture().await;
    let peer = Identity {
        node_id: "peer".into(),
        ..identity.clone()
    };
    store.admit(&peer).await.unwrap();
    let mut chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(&identity, "chat").await.unwrap();
    messages[1].role = Role::Assistant;
    for target in [&identity, &peer] {
        if target.node_id == peer.node_id {
            chat.provider = Provider::ClaudeCode;
            chat.project = Some("other-project".into());
            chat.subagent = Some(crate::silver::subagent::Subagent {
                role: Some("worker".into()),
                ..Default::default()
            });
            for message in &mut messages {
                message.created_at = message.created_at.map(|timestamp| timestamp + 10_000);
            }
        }
        let mut transaction = store.write(target).await.unwrap();
        replace_chat(&mut transaction, target, &chat, &messages)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
    }
    let turn_ids: Vec<String> = sqlx::query_scalar(
        "SELECT turn_id FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND id IN('message-0','message-2') ORDER BY id",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_all(&store.pool)
    .await
    .unwrap();
    let [first, undated] = turn_ids.as_slice() else {
        panic!("two canonical turns expected")
    };
    assert_ne!(first, undated);

    // A valid empty turn exercises the existing null-selection behavior.
    // The same-chat foreign key must reject borrowing a message from another chat.
    chat.id = "empty-chat".into();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat, &[])
        .await
        .unwrap();
    sqlx::query("INSERT INTO mash.turns(group_id,node_id,id,chat_id,revision,boundary,closed) VALUES($1,$2,'empty-turn','empty-chat','fixture','start',true)")
        .bind(&identity.group_id).bind(&identity.node_id)
        .execute(&mut *transaction).await.unwrap();
    transaction.commit().await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    sqlx::query("UPDATE mash.messages SET turn_id='empty-turn' WHERE group_id=$1 AND node_id=$2 AND id='message-0'")
        .bind(&identity.group_id).bind(&identity.node_id)
        .execute(&mut *transaction).await.unwrap();
    let error = sqlx::query("SET CONSTRAINTS ALL IMMEDIATE")
        .execute(&mut *transaction)
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("23503")
    );
    transaction.rollback().await.unwrap();

    let allowed = [identity.node_id.clone(), peer.node_id.clone()];
    let mut request = query("SELECT source_id,id FROM turns ORDER BY source_id,id");
    let all = store.analyze(&identity, &allowed, &request).await.unwrap();
    let source = |node: &str| {
        all.provenance
            .sources
            .iter()
            .find(|source| source.node == node)
            .unwrap()
            .id
            .as_str()
    };
    let own = source(&identity.node_id);
    let remote = source(&peer.node_id);
    let both = keys(&[
        (own, first),
        (own, undated),
        (remote, first),
        (remote, undated),
    ]);
    let mut complete = both.clone();
    complete.insert((own.into(), "empty-turn".into()));
    let own_only = keys(&[(own, first), (own, undated)]);
    let peer_only = keys(&[(remote, first), (remote, undated)]);
    let turn = TurnRef {
        source_id: remote.into(),
        chat_id: "chat".into(),
        turn_id: undated.clone(),
    };
    let cases = [
        (None, complete),
        (Some(QueryScope::default()), both),
        (
            Some(QueryScope {
                exclude_subagents: true,
                ..Default::default()
            }),
            own_only.clone(),
        ),
        (
            Some(QueryScope {
                sources: Some(vec![own.into()]),
                ..Default::default()
            }),
            own_only.clone(),
        ),
        (
            Some(QueryScope {
                projects: Some(vec!["mash".into()]),
                ..Default::default()
            }),
            own_only.clone(),
        ),
        (
            Some(QueryScope {
                agents: Some(vec![Provider::Opencode]),
                ..Default::default()
            }),
            own_only,
        ),
        (
            Some(QueryScope {
                chats: Some(vec![ChatRef {
                    source_id: remote.into(),
                    chat_id: "chat".into(),
                }]),
                ..Default::default()
            }),
            peer_only,
        ),
        (
            Some(QueryScope {
                start: Some(1500),
                end: Some(2500),
                ..Default::default()
            }),
            keys(&[(own, first)]),
        ),
        (
            Some(QueryScope {
                start: Some(11_500),
                end: Some(12_000),
                ..Default::default()
            }),
            BTreeSet::new(),
        ),
        (
            Some(QueryScope {
                start: Some(12_000),
                end: Some(12_001),
                ..Default::default()
            }),
            keys(&[(remote, first)]),
        ),
        (
            Some(QueryScope {
                turns: Some(vec![turn.clone()]),
                ..Default::default()
            }),
            keys(&[(remote, undated)]),
        ),
        (
            Some(QueryScope {
                turns: Some(vec![turn]),
                start: Some(0),
                ..Default::default()
            }),
            BTreeSet::new(),
        ),
        (
            Some(QueryScope {
                chats: Some(vec![]),
                ..Default::default()
            }),
            BTreeSet::new(),
        ),
    ];
    for (selection, expected) in cases {
        request.selection = selection;
        let result = store.analyze(&identity, &allowed, &request).await.unwrap();
        let actual = result
            .rows
            .iter()
            .map(|row| {
                let [Scalar::Text(source), Scalar::Text(turn)] = row.as_slice() else {
                    panic!("source and turn remain TEXT")
                };
                (source.clone(), turn.clone())
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(result.rows.len(), actual.len());
        assert_eq!(actual, expected, "{:?}", request.selection);
        if let Some(selected) = &request.selection {
            let undated = if selected.start.is_none() && selected.end.is_none() {
                0
            } else if selected.turns.is_some() {
                1
            } else {
                2
            };
            assert_eq!(result.provenance.excluded_undated_messages, undated);
        }
        assert_eq!(
            result.provenance.source_revision,
            all.provenance.source_revision
        );
        assert_eq!(result.warnings, all.warnings);
    }
    store.retire(&identity).await.unwrap();
    store.retire(&peer).await.unwrap();
}
