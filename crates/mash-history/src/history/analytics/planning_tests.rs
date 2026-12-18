use super::{Limits, Query, QueryScope, Scalar, tests::fixture};
use sqlx::{AssertSqlSafe, types::Json};
use std::collections::BTreeMap;

fn assert_narrow_plan(value: &serde_json::Value) {
    match value {
        serde_json::Value::Object(fields) => {
            if fields.get("Node Type").and_then(|v| v.as_str()) == Some("CTE Scan") {
                let name = fields.get("CTE Name").and_then(|v| v.as_str());
                match name {
                    Some("mash_query_nodes") => {}
                    Some(
                        "mash_query_date_chat_keys"
                        | "mash_query_topic_chat_keys"
                        | "mash_query_dialogue_keys"
                        | "mash_query_topic_members"
                        | "mash_query_topic_labels",
                    ) => assert_eq!(
                        fields
                            .get("Actual Loops")
                            .and_then(serde_json::Value::as_u64),
                        Some(0),
                        "a metadata read must not execute {name:?}"
                    ),
                    _ => panic!("unexpected materialized selection {name:?}"),
                }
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
            assert_ne!(
                fields.get("Relation Name").and_then(|v| v.as_str()),
                Some("project_lookup"),
                "queries that do not use project resolution must prune its joins"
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
            "EXPLAIN (ANALYZE,VERBOSE,FORMAT JSON) {} {} {query}",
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

fn executes_date_chat_keys(plan: &serde_json::Value) -> bool {
    (plan["Subplan Name"] == "CTE mash_query_date_chat_keys"
        && plan["Actual Loops"].as_u64().unwrap_or_default() > 0)
        || plan["Plans"]
            .as_array()
            .is_some_and(|children| children.iter().any(executes_date_chat_keys))
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_chat_counts_use_date_membership_only_for_short_periods() {
    let (store, identity) = fixture().await;
    let nodes = [identity.node_id.clone()];
    let first = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut empty = first;
    empty.id = "without-messages".into();
    let mut write = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut write, &identity, &empty, &[])
        .await
        .unwrap();
    write.commit().await.unwrap();

    let statement = format!(
        "{} SELECT count(*) FROM mash_query_data_chats",
        super::SCOPE
    );
    let explain = format!("EXPLAIN (ANALYZE,FORMAT JSON) {statement}");
    let mut session = store
        .analytics_session(&identity.group_id, &nodes, 10_000)
        .await
        .unwrap();
    for (selection, expected, date_first) in [
        (serde_json::json!({"start": 1000, "end": 1001}), 1, true),
        (serde_json::json!({"start": 0, "end": 1000}), 0, true),
        (serde_json::json!({"start": 2000}), 1, false),
        (
            serde_json::json!({"start": 0, "end": 2_764_800_000_i64}),
            1,
            false,
        ),
        (
            serde_json::json!({"start": 1000, "end": 1001, "chats": []}),
            0,
            false,
        ),
        (
            serde_json::json!({"start": 1000, "end": 1001, "turns": []}),
            0,
            false,
        ),
        (serde_json::Value::Null, 2, false),
    ] {
        let context = serde_json::json!({"nodes": nodes, "selection": selection});
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(statement.as_str()))
            .bind(&identity.group_id)
            .bind(Json(&context))
            .fetch_one(session.connection())
            .await
            .unwrap();
        assert_eq!(count, expected, "{selection}");
        let plan: Json<serde_json::Value> = sqlx::query_scalar(AssertSqlSafe(explain.as_str()))
            .bind(&identity.group_id)
            .bind(Json(&context))
            .fetch_one(session.connection())
            .await
            .unwrap();
        assert_eq!(
            executes_date_chat_keys(&plan.0[0]["Plan"]),
            date_first,
            "{selection}"
        );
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
