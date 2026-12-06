use super::{
    QueryScope, SCOPE, TOOLS, output,
    tests::{fixture, query},
};
use crate::history::tests::hypercore::compress;
use sqlx::{AssertSqlSafe, Executor, SqlSafeStr, Statement, postgres::PgTypeInfo, types::Json};

#[tokio::test]
#[ignore = "requires disposable TimescaleDB owner and restricted analytics reader URLs"]
async fn postgres_hypercore_compressed_queries_preserve_heap_results_and_types() {
    let (store, identity) = fixture().await;
    let mut connection = store.pool.acquire().await.unwrap();
    compress(&mut connection, &identity).await;
    drop(connection);
    let nodes = [identity.node_id.clone()];
    let heap_scope = SCOPE.replace(
        "SELECT m.* FROM mash_analytics_v1.message_analytics m",
        "SELECT m.*,coalesce(m.created_at_ms,0) AS partition_key FROM mash_analytics_v1.messages m",
    );
    for selection in [
        None,
        Some(QueryScope::default()),
        Some(QueryScope {
            start: Some(1500),
            ..Default::default()
        }),
        Some(QueryScope {
            end: Some(1500),
            ..Default::default()
        }),
        Some(QueryScope {
            start: Some(0),
            end: Some(1000),
            ..Default::default()
        }),
    ] {
        for sql in [
            "SELECT * FROM messages ORDER BY source_id,id",
            "SELECT role,count(*) AS messages,sum(dialogue_characters) AS characters,avg(dialogue_characters) AS mean FROM messages GROUP BY role ORDER BY role",
            "SELECT c.agent,m.node,count(*) AS prompts FROM messages m JOIN chats c ON(c.source_id,c.id)=(m.source_id,m.chat_id) WHERE m.role='user' AND m.has_dialogue GROUP BY c.agent,m.node ORDER BY c.agent,m.node",
            "SELECT date_trunc('day',created_at) AS day,count(*) AS messages FROM messages GROUP BY day ORDER BY day NULLS FIRST",
            "SELECT percentile_cont(0.5) WITHIN GROUP(ORDER BY dialogue_characters) AS median FROM messages",
            "SELECT count(*) AS matches FROM messages WHERE has_dialogue AND lower(dialogue_text) LIKE '%question%'",
            "SELECT * FROM turns ORDER BY source_id,id",
        ] {
            let mut request = query(sql);
            request.selection.clone_from(&selection);
            let actual = store.analyze(&identity, &nodes, &request).await.unwrap();
            let checked = super::sql::check(sql, &[]).unwrap();
            let context = serde_json::json!({"nodes": nodes, "selection": selection});
            let mut session = store
                .analytics_session(&identity.group_id, &nodes, 10_000)
                .await
                .unwrap();
            let expected_sql =
                format!("{heap_scope}{TOOLS} SELECT * FROM ({}) answer", checked.sql);
            let statement = session
                .connection()
                .prepare_with(
                    AssertSqlSafe(expected_sql.clone()).into_sql_str(),
                    &[
                        PgTypeInfo::with_name("text"),
                        PgTypeInfo::with_name("jsonb"),
                    ],
                )
                .await
                .unwrap();
            let columns = output::columns(statement.columns()).unwrap();
            assert_eq!(
                serde_json::to_value(&actual.columns).unwrap(),
                serde_json::to_value(&columns).unwrap()
            );
            let wrapped = format!("SELECT row_to_json(result)::text FROM ({expected_sql}) result");
            let rows: Vec<String> = sqlx::query_scalar(AssertSqlSafe(wrapped))
                .bind(&identity.group_id)
                .bind(Json(&context))
                .fetch_all(session.connection())
                .await
                .unwrap();
            let rows: Vec<_> = rows
                .iter()
                .map(|row| output::row(row, &columns).unwrap())
                .collect();
            assert_eq!(actual.rows, rows, "{sql}");
            let groups: Vec<String> = sqlx::query_scalar(
                "SELECT DISTINCT group_id FROM mash_analytics_v1.message_analytics",
            )
            .fetch_all(session.connection())
            .await
            .unwrap();
            assert_eq!(groups, vec![identity.group_id.clone()]);
            session.finish().await.unwrap();
        }
    }
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB owner and restricted analytics reader URLs"]
async fn postgres_hypercore_protected_partition_bounds_prune_compressed_chunks() {
    let (store, identity) = fixture().await;
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let template = store.chat_messages(&identity, "chat").await.unwrap()[0].clone();
    let messages: Vec<_> = (0..12)
        .map(|week| {
            let mut message = template.clone();
            message.id = format!("week-{week}");
            message.ordinal = week;
            message.created_at = Some(week * 604_800_000 + 1);
            message
        })
        .collect();
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let mut connection = store.pool.acquire().await.unwrap();
    compress(&mut connection, &identity).await;
    drop(connection);
    let nodes = [identity.node_id.clone()];
    let mut scans = Vec::new();
    for selection in [
        None,
        Some(QueryScope {
            start: Some(3 * 604_800_000),
            end: Some(4 * 604_800_000),
            ..Default::default()
        }),
    ] {
        let mut request = query("SELECT count(*) AS messages FROM messages");
        request.selection.clone_from(&selection);
        let actual = store.analyze(&identity, &nodes, &request).await.unwrap();
        assert_eq!(
            actual.rows,
            vec![vec![super::Scalar::Integer(if selection.is_some() {
                1
            } else {
                12
            })]]
        );
        let context = serde_json::json!({"nodes": nodes, "selection": selection});
        let mut session = store
            .analytics_session(&identity.group_id, &nodes, 10_000)
            .await
            .unwrap();
        let sql = format!(
            "EXPLAIN {SCOPE} SELECT row_to_json(answer)::text FROM (SELECT count(*) FROM mash_query_data_messages) answer"
        );
        let bloom: String =
            sqlx::query_scalar("SELECT current_setting('timescaledb.enable_sparse_index_bloom')")
                .fetch_one(session.connection())
                .await
                .unwrap();
        assert_eq!(bloom, "off");
        let lines: Vec<String> = sqlx::query_scalar(AssertSqlSafe(sql))
            .bind(&identity.group_id)
            .bind(Json(&context))
            .fetch_all(session.connection())
            .await
            .unwrap();
        assert!(!lines.iter().any(|line| line.contains("bloom1_")));
        assert!(!lines.iter().any(|line| line.contains("message_payloads")));
        scans.push(
            lines
                .iter()
                .filter(|line| line.contains("Custom Scan (ColumnarScan)"))
                .count(),
        );
        session.finish().await.unwrap();
    }
    assert!(scans[0] >= 12, "unbounded plan scans {scans:?}");
    assert_eq!(scans[1], 1, "bounded plan scans {scans:?}");
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB owner and restricted analytics reader URLs"]
async fn postgres_hypercore_repeatable_reader_preserves_atomic_replacement() {
    let (store, identity) = fixture().await;
    let nodes = [identity.node_id.clone()];
    let mut connection = store.pool.acquire().await.unwrap();
    compress(&mut connection, &identity).await;
    drop(connection);
    let mut reader = store
        .analytics_session(&identity.group_id, &nodes, 10_000)
        .await
        .unwrap();
    let old: (i64, String) = sqlx::query_as(
        "SELECT sum(dialogue_characters)::bigint,min(dialogue_text) FROM mash_analytics_v1.message_analytics",
    ).fetch_one(reader.connection()).await.unwrap();
    assert_eq!(old, (30, "Question 0".into()));
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(&identity, "chat").await.unwrap();
    messages.truncate(1);
    messages[0].projection = "corrected".into();
    let mut writer = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut writer, &identity, &chat, &messages)
        .await
        .unwrap();
    writer.commit().await.unwrap();
    let retained: (i64, String) = sqlx::query_as(
        "SELECT sum(dialogue_characters)::bigint,min(dialogue_text) FROM mash_analytics_v1.message_analytics",
    ).fetch_one(reader.connection()).await.unwrap();
    assert_eq!(retained, old);
    reader.finish().await.unwrap();
    let fresh = store
        .analyze(
            &identity,
            &nodes,
            &query("SELECT sum(dialogue_characters)::bigint,min(dialogue_text) FROM messages"),
        )
        .await
        .unwrap();
    assert_eq!(
        fresh.rows,
        vec![vec![
            super::Scalar::Integer(9),
            super::Scalar::Text("corrected".into())
        ]]
    );
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB owner and restricted analytics reader URLs"]
async fn postgres_hypercore_nullable_date_pruning_preserves_source_warning_counts() {
    let (store, identity) = fixture().await;
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(&identity, "chat").await.unwrap();
    messages[0].created_at = Some(0);
    messages[2].projection = "undated\0text".into();
    let mut negative = messages[0].clone();
    negative.id = "negative".into();
    negative.ordinal = 3;
    negative.created_at = Some(-1);
    messages.push(negative);
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let mut connection = store.pool.acquire().await.unwrap();
    compress(&mut connection, &identity).await;
    drop(connection);
    let nodes = [identity.node_id.clone()];
    for (start, end) in [
        (Some(2500), None),
        (None, Some(0)),
        (Some(1500), Some(2500)),
        (Some(0), Some(1)),
        (Some(-1), Some(0)),
        (None, None),
    ] {
        for text in [None, Some(super::Text::User), Some(super::Text::Dialogue)] {
            let request = super::SourceQuery {
                nodes: None,
                selection: Some(super::Selection {
                    text,
                    start,
                    end,
                    ..Default::default()
                }),
            };
            let actual = store
                .analytics_source(&identity, &nodes, &request)
                .await
                .unwrap();
            let expected: Vec<_> = messages
                .iter()
                .filter(|message| match message.created_at {
                    Some(date) => {
                        start.is_none_or(|bound| date >= bound)
                            && end.is_none_or(|bound| date < bound)
                    }
                    None => text.is_some() || (start.is_none() && end.is_none()),
                })
                .map(|message| message.id.as_str())
                .collect();
            assert_eq!(
                actual
                    .messages
                    .iter()
                    .map(|message| message.id.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            let includes_undated = expected.contains(&"message-2");
            assert_eq!(actual.warnings.len(), usize::from(includes_undated));
            assert_eq!(
                actual.excluded_undated_messages,
                u64::from(!includes_undated)
            );
            assert_eq!(actual.chats.len(), 1);
            assert!(actual.evidence.is_empty());
        }
    }
    store.retire(&identity).await.unwrap();
}
