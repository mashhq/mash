use super::{chat, event, machine, remove, token, write_chat};
use crate::history::HistoryStore;
use mash_protocol::analytics::{Limits, Query, Scalar};
use mash_protocol::usage::{Command, Observation, Outcome, Subject, Surface, Upload};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_usage_client_replay_preserves_reads_and_obeys_forget() {
    let store = HistoryStore::for_test_with_analytics().await.unwrap();
    let group = token().unwrap();
    let caller = machine(&store, &group, "caller").await;
    let holder = machine(&store, &group, "holder").await;
    let foreign_group = token().unwrap();
    let foreign = machine(&store, &foreign_group, "caller").await;
    write_chat(&store, &holder, "forgotten").await;
    let id = "11".repeat(16);
    let mut read = event(&caller, 4, vec![chat("holder", "forgotten", 0)]);
    read.call_id = Some(id.clone());
    store.record_usage(&[read.clone(), read]).await.unwrap();
    let upload = Upload {
        fence: store.usage_fence(&caller).await.unwrap().unwrap(),
        observations: vec![Observation {
            call_id: id.clone(),
            at_ms: 3,
            command: Command::Search,
            surface: Surface::Mcp,
            client: None,
            outcome: Outcome::Incomplete,
            error_kind: None,
            duration_ms: 25,
            result_count: Some(1),
            ranks: vec![],
            subjects: vec![Subject::Chat {
                node: "holder".into(),
                chat: "forgotten".into(),
            }],
        }],
    };
    for identity in [&caller, &caller, &foreign] {
        let receipt = store
            .record_client_usage(identity, upload.clone(), 0, 100)
            .await
            .unwrap();
        assert_eq!(receipt.acknowledged, std::slice::from_ref(&id));
    }
    let counts = || async {
        sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT count(*) FILTER(WHERE client_event_id IS NULL AND group_id=$1),
                    count(*) FILTER(WHERE client_event_id IS NOT NULL AND group_id=$1),
                    count(*) FILTER(WHERE group_id=$2)
             FROM mash.usage_events WHERE call_id=$3",
        )
        .bind(&group)
        .bind(&foreign_group)
        .bind(&id)
        .fetch_one(&store.pool)
        .await
        .unwrap()
    };
    assert_eq!(counts().await, (2, 1, 0));
    let query = Query {
        nodes: None,
        selection: None,
        sql: "SELECT (SELECT count(*) FROM usage) AS reads,
                     (SELECT count(*) FROM usage_client) AS observations,
                     (SELECT count(*) FROM usage_client_results) AS subjects"
            .into(),
        parameters: std::collections::BTreeMap::new(),
        limits: Limits::default(),
    };
    for (identity, nodes, expected) in [
        (&caller, vec![caller.node_id.clone()], [2, 1, 0]),
        (
            &caller,
            vec![caller.node_id.clone(), holder.node_id.clone()],
            [2, 1, 1],
        ),
        (&foreign, vec![foreign.node_id.clone()], [0, 0, 0]),
    ] {
        let rows = store.analyze(identity, &nodes, &query).await.unwrap().rows;
        assert_eq!(rows, [expected.map(Scalar::Integer)]);
    }
    assert!(store.forget(&holder, "forgotten").await.unwrap().forgotten);
    store
        .record_client_usage(&caller, upload.clone(), 0, 100)
        .await
        .unwrap();
    let mut delayed = upload;
    delayed.fence = store.usage_fence(&caller).await.unwrap().unwrap();
    delayed.observations[0].subjects.clear();
    store
        .record_client_usage(&caller, delayed, 0, 100)
        .await
        .unwrap();
    assert_eq!(counts().await, (0, 0, 0));
    remove(&store, &group).await;
    remove(&store, &foreign_group).await;
}
