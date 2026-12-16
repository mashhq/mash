//! Who sees the read signal: reads the authorized machines made, of records
//! the authorized machines hold, within the selected period.
use super::{Read, save};
use crate::history::analytics::{
    QueryScope, Scalar,
    memory_tests::{codex_chat, read, store, text},
    tests::query,
};
use crate::shared::server::Identity;
use sqlx::AssertSqlSafe;

#[expect(clippy::too_many_lines, reason = "one seeded log read from every side")]
#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_reads_enforce_authorized_scope_on_both_machines() {
    let (store, identity) = store().await;
    let group = identity.group_id.as_str();
    let laptop = Identity {
        node_id: "laptop".into(),
        ..identity.clone()
    };
    store.admit(&laptop).await.unwrap();
    codex_chat(&store, &laptop).await;
    let stranger = Identity {
        group_id: crate::history::token().unwrap(),
        ..identity.clone()
    };
    store.admit(&stranger).await.unwrap();
    let here = save(&store, &identity, "Here", "message-0").await.record_id;
    let there = save(&store, &laptop, "There", "codex-0").await.record_id;
    for event in [
        Read::asked("recall_records", 1_000).naming("analytics", &here),
        // A group recall names another machine's record.
        Read::asked("recall_records", 2_000).naming("laptop", &there),
        Read::asked("recall_records", 3_000)
            .on("laptop")
            .naming("analytics", &here),
        Read::asked("recall_records", 4_000)
            .on("laptop")
            .naming("laptop", &there),
        Read::asked("recall_records", 5_000),
        Read::asked("recall_records", 6_000).on("laptop"),
    ] {
        event.seed(&store, group).await;
    }
    // Another group's reads never show, even of a record with the same ID.
    Read::asked("recall_records", 7_000)
        .naming("analytics", &here)
        .seed(&store, &stranger.group_id)
        .await;
    Read::asked("recall_records", 8_000)
        .seed(&store, &stranger.group_id)
        .await;
    let pairs = "SELECT node,machine FROM memory_reads ORDER BY read_at";
    let (analytics, other) = (text("analytics"), text("laptop"));
    let both = [identity.node_id.clone(), laptop.node_id.clone()];
    assert_eq!(
        read(&store, &identity, &both, pairs).await,
        [
            [analytics.clone(), analytics.clone()],
            [analytics.clone(), other.clone()],
            [other.clone(), analytics.clone()],
            [other.clone(), other.clone()],
        ]
    );
    let one = [identity.node_id.clone()];
    assert_eq!(
        read(&store, &identity, &one, pairs).await,
        [[analytics.clone(), analytics.clone()]]
    );
    assert_eq!(
        read(&store, &identity, &one, "SELECT node FROM memory_misses").await,
        [[analytics.clone()]]
    );
    assert_eq!(
        read(
            &store,
            &identity,
            &both,
            "SELECT count(*) FROM memory_misses"
        )
        .await,
        [[Scalar::Integer(2)]]
    );
    // The selected period bounds both views by the time of the read.
    let mut later = query(
        "SELECT (SELECT count(*) FROM memory_reads) AS reads,(SELECT count(*) FROM memory_misses) AS misses",
    );
    later.selection = Some(QueryScope {
        start: Some(3_500),
        end: Some(5_500),
        ..Default::default()
    });
    assert_eq!(
        store.analyze(&identity, &both, &later).await.unwrap().rows,
        [[Scalar::Integer(1), Scalar::Integer(1)]]
    );

    // The reader's own session sees the same, and never the log's table.
    let mut session = store
        .analytics_session(&identity.group_id, &one, 10_000)
        .await
        .unwrap();
    for view in ["memory_reads", "memory_misses"] {
        let machines: Vec<String> = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT DISTINCT node_id FROM mash_analytics_v1.{view}"
        )))
        .fetch_all(session.connection())
        .await
        .unwrap();
        assert_eq!(machines, ["analytics"], "{view}");
    }
    let holders: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT machine FROM mash_analytics_v1.memory_reads")
            .fetch_all(session.connection())
            .await
            .unwrap();
    assert_eq!(holders, ["analytics"]);
    assert!(
        sqlx::query("SELECT * FROM mash.usage_events")
            .execute(session.connection())
            .await
            .is_err()
    );
    session.finish().await.unwrap();
    // A reader connection without an installed authorization sees nothing.
    let mut connection = store
        .analytics_pool
        .as_ref()
        .unwrap()
        .acquire()
        .await
        .unwrap();
    for view in ["memory_reads", "memory_misses"] {
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT count(*) FROM mash_analytics_v1.{view}"
        )))
        .fetch_one(&mut *connection)
        .await
        .unwrap();
        assert_eq!(count, 0, "{view}");
    }
    drop(connection);
    for machine in [&laptop, &identity, &stranger] {
        sqlx::query("DELETE FROM mash.machines WHERE group_id=$1 AND node_id=$2")
            .bind(&machine.group_id)
            .bind(&machine.node_id)
            .execute(&store.pool)
            .await
            .unwrap();
    }
}
