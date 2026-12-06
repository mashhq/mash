use super::{Limits, Query, QueryScope, Scalar, tests::fixture};
use sqlx::{AssertSqlSafe, types::Json};
use std::collections::BTreeMap;

fn assert_narrow_plan(value: &serde_json::Value) {
    match value {
        serde_json::Value::Object(fields) => {
            if fields.get("Node Type").and_then(|v| v.as_str()) == Some("CTE Scan") {
                assert_eq!(
                    fields.get("CTE Name").and_then(|v| v.as_str()),
                    Some("mash_query_nodes")
                );
            }
            if let Some(output) = fields.get("Output").and_then(|v| v.as_array()) {
                for expression in output {
                    let expression = expression.as_str().unwrap();
                    assert!(!expression.contains("display_content"), "{expression}");
                    assert!(!expression.contains("display_projection"), "{expression}");
                    assert!(!expression.contains("display_tools"), "{expression}");
                }
            }
            assert_ne!(
                fields.get("Relation Name").and_then(|v| v.as_str()),
                Some("message_payloads")
            );
            for value in fields.values() {
                assert_narrow_plan(value);
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                assert_narrow_plan(value);
            }
        }
        _ => {}
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_metadata_plans_prune_history_text_and_inline_scope() {
    let (store, identity) = fixture().await;
    let nodes = [identity.node_id.clone()];
    let context = serde_json::json!({"nodes": nodes, "selection": {"start": 1500}});
    let mut session = store
        .analytics_session(&identity.group_id, &nodes, 10_000)
        .await
        .unwrap();
    for query in [
        "SELECT agent,count(*) FROM mash_query_data_chats GROUP BY agent",
        "SELECT EXISTS(SELECT 1 FROM mash_query_candidate_messages WHERE analytical_nul)",
        "SELECT count(*) FROM mash_query_candidate_messages WHERE created_at_ms IS NULL",
        "SELECT count(*) FROM mash_query_data_tool_calls WHERE duration_ms IS NOT NULL",
        "SELECT count(*) FROM mash_query_data_turns",
        "SELECT model_id,count(*) FROM mash_query_data_messages GROUP BY model_id",
        "SELECT avg(dialogue_characters) FROM mash_query_data_messages WHERE has_dialogue",
        "SELECT c.agent,m.node,count(*) FROM mash_query_data_messages m JOIN mash_query_data_chats c ON(c.source_id,c.id)=(m.source_id,m.chat_id) WHERE m.role='user' AND m.has_dialogue GROUP BY c.agent,m.node",
    ] {
        let statement = format!(
            "EXPLAIN (VERBOSE,FORMAT JSON) {} {} {query}",
            super::SCOPE,
            include_str!("tools.sql")
        );
        let plan: Json<serde_json::Value> = sqlx::query_scalar(AssertSqlSafe(statement))
            .bind(&identity.group_id)
            .bind(Json(&context))
            .fetch_one(session.connection())
            .await
            .unwrap();
        assert_narrow_plan(&plan.0);
    }
    session.finish().await.unwrap();
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_chat_warning_is_inherited_and_cleared_on_replacement() {
    let (store, identity) = fixture().await;
    let mut chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let messages = store.chat_messages(&identity, "chat").await.unwrap();
    let nodes = [identity.node_id.clone()];
    for title in ["title\0with NUL", "plain title"] {
        chat.title = Some(title.into());
        let mut transaction = store.write(&identity).await.unwrap();
        crate::history::replace_chat(&mut transaction, &identity, &chat, &messages)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        let flagged: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM mash.messages WHERE group_id=$1 AND analytical_nul",
        )
        .bind(&identity.group_id)
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(flagged, if title.contains('\0') { 3 } else { 0 });
        let mut request = Query {
            nodes: None,
            selection: Some(QueryScope {
                start: Some(1500),
                ..Default::default()
            }),
            sql: "SELECT count(*) FROM messages".into(),
            parameters: BTreeMap::default(),
            limits: Limits::default(),
        };
        let result = store.analyze(&identity, &nodes, &request).await.unwrap();
        assert_eq!(result.rows, vec![vec![Scalar::Integer(1)]]);
        assert_eq!(result.warnings.is_empty(), !title.contains('\0'));
        request.selection.as_mut().unwrap().start = Some(3000);
        assert_eq!(
            store
                .analyze(&identity, &nodes, &request)
                .await
                .unwrap()
                .warnings,
            Vec::<String>::new()
        );
    }
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_migration_backfills_existing_chat_warning_flags() {
    let (store, identity) = fixture().await;
    let mut transaction = store.write(&identity).await.unwrap();
    // Schema 15 stored the chat flag separately from its otherwise plain rows.
    sqlx::query("UPDATE mash.chats SET title=$2,display_title='old␀title',analytical_nul=true WHERE group_id=$1")
        .bind(&identity.group_id).bind(b"old\0title".as_slice())
        .execute(&mut *transaction).await.unwrap();
    let before: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.messages WHERE group_id=$1 AND analytical_nul",
    )
    .bind(&identity.group_id)
    .fetch_one(&mut *transaction)
    .await
    .unwrap();
    assert_eq!(before, 0);
    let migration = include_str!("../../../migrations/16_analytics_statement_scope.sql");
    let update = migration
        .split("UPDATE mash.messages")
        .nth(1)
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    sqlx::query(AssertSqlSafe(format!("UPDATE mash.messages{update}")))
        .execute(&mut *transaction)
        .await
        .unwrap();
    let after: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.messages WHERE group_id=$1 AND analytical_nul",
    )
    .bind(&identity.group_id)
    .fetch_one(&mut *transaction)
    .await
    .unwrap();
    assert_eq!(after, 3);
    transaction.rollback().await.unwrap();
    store.retire(&identity).await.unwrap();
}
