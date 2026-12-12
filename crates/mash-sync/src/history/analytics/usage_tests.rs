//! The usage log's analytical views: scoped to the authorized group and
//! machines like history, joined to the chats an event named, and filtered
//! by the selected period.
use super::tests::{fixture, query};
use super::{QueryScope, Scalar};
use crate::history::usage::{Event, Operation, Outcome, Reference, Via};
use crate::shared::server::Identity;

fn search(identity: &Identity, at_ms: i64, words: &str) -> Event {
    Event {
        group_id: identity.group_id.clone(),
        node_id: identity.node_id.clone(),
        at_ms,
        operation: Operation::Search,
        caller: Some(mash_model::caller::Kind::Raycast),
        client: None,
        client_version: None,
        mash_version: None,
        caller_session: None,
        call_id: Some(format!("call-{at_ms}")),
        query: Some(words.into()),
        parameters: serde_json::json!({}),
        outcome: Outcome::Ok,
        error_kind: None,
        result_count: Some(1),
        results: vec![Reference {
            node: "analytics".into(),
            chat: Some("chat".into()),
            message: Some("message-0".into()),
            rank: Some(0),
            via: Some(Via::Semantic),
            ..Reference::default()
        }],
        latency_ms: 5,
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_usage_is_scoped_like_history_and_joins_the_chats_it_named() {
    let (store, identity) = fixture().await;
    let neighbour = Identity {
        node_id: "neighbour".into(),
        ..identity.clone()
    };
    store.admit(&neighbour).await.unwrap();
    let stranger = Identity {
        group_id: crate::history::token().unwrap(),
        ..identity.clone()
    };
    store.admit(&stranger).await.unwrap();
    store
        .record_usage(&[
            search(&identity, 1_000, "own words"),
            search(&neighbour, 2_000, "neighbour words"),
            search(&stranger, 3_000, "stranger words"),
        ])
        .await
        .unwrap();
    let own = [identity.node_id.clone()];
    let rows = |sql: &str| query(sql);
    let words = store
        .analyze(
            &identity,
            &own,
            &rows("SELECT query,caller,node,call_id FROM usage"),
        )
        .await
        .unwrap()
        .rows;
    assert_eq!(
        words,
        vec![vec![
            Scalar::Text("own words".into()),
            Scalar::Text("raycast".into()),
            Scalar::Text("analytics".into()),
            Scalar::Text("call-1000".into())
        ]]
    );
    let both = [identity.node_id.clone(), neighbour.node_id.clone()];
    let joined = store
        .analyze(
            &identity,
            &both,
            &rows(
                "SELECT u.query,c.title,r.rank,r.via FROM usage u
                 JOIN usage_results r ON (r.usage_source_id,r.usage_id)=(u.source_id,u.id)
                 JOIN chats c ON (c.source_id,c.id)=(r.source_id,r.chat_id)
                 ORDER BY u.occurred_at",
            ),
        )
        .await
        .unwrap()
        .rows;
    let title = Scalar::Text("Postgres analysis".into());
    assert_eq!(joined.len(), 2, "{joined:?}");
    assert_eq!(joined[1][0], Scalar::Text("neighbour words".into()));
    assert_eq!(joined[1][1], title);
    assert_eq!(joined[1][3], Scalar::Text("semantic".into()));
    let mut later = rows("SELECT count(*) AS events FROM usage");
    later.selection = Some(QueryScope {
        start: Some(1_500),
        ..Default::default()
    });
    assert_eq!(
        store.analyze(&identity, &both, &later).await.unwrap().rows,
        vec![vec![Scalar::Integer(1)]]
    );
    // Forgetting the chat leaves no event that named it.
    store.forget(&identity, "chat").await.unwrap();
    assert_eq!(
        store
            .analyze(
                &identity,
                &both,
                &rows("SELECT count(*) AS events FROM usage")
            )
            .await
            .unwrap()
            .rows,
        vec![vec![Scalar::Integer(0)]]
    );
    for machine in [&identity, &neighbour, &stranger] {
        sqlx::query("DELETE FROM mash.machines WHERE group_id=$1 AND node_id=$2")
            .bind(&machine.group_id)
            .bind(&machine.node_id)
            .execute(&store.pool)
            .await
            .unwrap();
    }
}
