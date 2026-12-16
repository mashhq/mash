use super::*;
use crate::{
    history::HistoryStore,
    shared::{
        protocol::{ChatRecord, MessageRecord},
        server::Identity,
    },
};
use std::collections::BTreeMap;

pub(super) fn query(sql: &str) -> Query {
    Query {
        nodes: None,
        selection: None,
        sql: sql.into(),
        parameters: BTreeMap::new(),
        limits: Limits::default(),
    }
}

pub(in crate::history) async fn fixture() -> (HistoryStore, Identity) {
    let store = HistoryStore::open_with_analytics(
        &std::env::var("MASH_TEST_POSTGRES_URL").unwrap(),
        &std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap(),
    )
    .await
    .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "analytics".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let chat = ChatRecord {
        delivery: None,
        id: "chat".into(),
        provider: crate::provider::Provider::Opencode,
        title: Some("Postgres analysis".into()),
        project: Some("mash".into()),
        repository: None,
        created_at: Some(1000),
        updated_at: Some(2000),
        enrichment: None,
        subagent: None,
        started: mash_model::chat_start::ChatStart::new(
            mash_model::chat_start::StartMode::Headless,
            Some("exec"),
        ),
    };
    let messages = [Some(1000), Some(2000), None]
        .into_iter()
        .enumerate()
        .map(|(index, created_at)| MessageRecord {
            source: None,
            id: format!("message-{index}"),
            chat_id: "chat".into(),
            ordinal: i64::try_from(index).unwrap(),
            role: crate::role::Role::User,
            content: format!("Question {index}"),
            projection: format!("Question {index}"),
            created_at,
            context: crate::message_context::MessageContext::Linear,
            attachments: Vec::new(),
            tools: crate::tools::Activity::default(),
            generation: None,
            vector: None,
            origin: mash_model::message_origin::MessageOrigin::Person,
        })
        .collect::<Vec<_>>();
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    (store, identity)
}

/// Give hand-written tool rows what the write of their chat stores with them:
/// each endpoint message's timestamp and turn.
pub(super) async fn record_tool_endpoints(store: &HistoryStore, identity: &Identity) {
    sqlx::query(
        "UPDATE mash.tool_activity t SET
            (call_created_at,call_turn_id)=(SELECT m.created_at,m.turn_id FROM mash.messages m
                WHERE (m.group_id,m.node_id,m.id)=(t.group_id,t.node_id,t.call_message_id)),
            (result_created_at,result_turn_id)=(SELECT m.created_at,m.turn_id FROM mash.messages m
                WHERE (m.group_id,m.node_id,m.id)=(t.group_id,t.node_id,t.result_message_id))
         WHERE t.group_id=$1 AND t.node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&store.pool)
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_scopes_named_parameters_and_preserves_numbers() {
    let (store, identity) = fixture().await;
    let allowed = [identity.node_id.clone()];
    let mut request = query(
        "WITH totals AS (SELECT c.agent,count(*) AS prompts FROM messages m JOIN chats c ON c.source_id=m.source_id AND c.id=m.chat_id WHERE m.role=$role GROUP BY c.agent) SELECT * FROM totals",
    );
    request
        .parameters
        .insert("role".into(), Scalar::Text("user".into()));
    let result = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert_eq!(
        result.rows,
        vec![vec![Scalar::Text("opencode".into()), Scalar::Integer(3)]]
    );
    assert_eq!(result.provenance.sources.len(), 1);
    let initial_revision = result.provenance.source_revision;
    request.selection = Some(super::QueryScope {
        start: Some(1500),
        ..Default::default()
    });
    let result = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert_eq!(result.rows[0][1], Scalar::Integer(1));
    assert_eq!(result.provenance.excluded_undated_messages, 1);
    assert_eq!(result.provenance.source_revision, initial_revision);
    let other = Identity {
        group_id: "different-group".into(),
        ..identity.clone()
    };
    assert_eq!(
        store
            .analyze(&other, &allowed, &request)
            .await
            .unwrap()
            .rows,
        Vec::<Vec<Scalar>>::new()
    );
    request.nodes = Some(vec!["unauthorized".into()]);
    assert!(store.analyze(&identity, &allowed, &request).await.is_err());
    let mut request = query(
        "SELECT $nothing IS NULL AS missing, $value::bigint AS exact, 0.1234567890123456789::numeric AS decimal",
    );
    request.parameters.insert("nothing".into(), Scalar::Null);
    request
        .parameters
        .insert("value".into(), Scalar::Integer(i64::MAX));
    assert_eq!(
        store
            .analyze(&identity, &allowed, &request)
            .await
            .unwrap()
            .rows,
        vec![vec![
            Scalar::Boolean(true),
            Scalar::Text(i64::MAX.to_string()),
            Scalar::Text("0.1234567890123456789".into())
        ]]
    );
    sqlx::query("UPDATE mash.record_state SET revision=revision+1 WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
    assert_ne!(
        store
            .analyze(&identity, &allowed, &query("SELECT 1 AS value"))
            .await
            .unwrap()
            .provenance
            .source_revision,
        initial_revision
    );
    store.retire(&identity).await.unwrap();
    assert_eq!(
        store
            .analyze(&identity, &allowed, &query("SELECT * FROM messages"))
            .await
            .unwrap()
            .rows,
        Vec::<Vec<Scalar>>::new()
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_enforces_output_and_execution_boundaries() {
    let (store, identity) = fixture().await;
    let allowed = [identity.node_id.clone()];
    let mut request = query("SELECT id,content FROM messages ORDER BY ordinal");
    request.limits.max_rows = 1;
    let result = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert!(result.truncated);
    assert_eq!(result.rows.len(), 1);
    let mut request = query(
        "SELECT string_agg(a.content,'') AS content FROM messages a CROSS JOIN messages b CROSS JOIN messages c CROSS JOIN messages d CROSS JOIN messages e",
    );
    request.limits.max_bytes = 1800;
    let result = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert!(result.truncated);
    assert_eq!(result.rows, Vec::<Vec<Scalar>>::new());
    assert!(serde_json::to_vec(&result).unwrap().len() <= 1800);
    for sql in [
        "SELECT * FROM mash.messages",
        "SELECT pg_sleep(1)",
        "SELECT 1 AS duplicate,2 AS duplicate",
        "SELECT count(*) FROM messages FOR UPDATE",
    ] {
        assert!(
            store
                .analyze(&identity, &allowed, &query(sql))
                .await
                .is_err(),
            "accepted {sql}"
        );
    }
    let empty = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT id FROM messages WHERE false"),
        )
        .await
        .unwrap();
    assert_eq!(empty.columns[0].name, "id");
    assert_eq!(empty.rows, Vec::<Vec<Scalar>>::new());
    let mut request = query(
        "SELECT count(*) FROM messages a CROSS JOIN messages b CROSS JOIN messages c CROSS JOIN messages d CROSS JOIN messages e CROSS JOIN messages f CROSS JOIN messages g CROSS JOIN messages h CROSS JOIN messages i CROSS JOIN messages j CROSS JOIN messages k CROSS JOIN messages l CROSS JOIN messages m CROSS JOIN messages n CROSS JOIN messages o CROSS JOIN messages p",
    );
    request.limits.timeout_ms = 25;
    assert!(store.analyze(&identity, &allowed, &request).await.is_err());
    store.ping().await.unwrap();
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_typed_queries_and_tool_endpoint_scope() {
    let (store, identity) = fixture().await;
    let allowed = [identity.node_id.clone()];
    for (request, count) in [
        (
            serde_json::json!({"target":"messages","filter":{"provider":"opencode","text":"QUESTION"},"group_by":"provider"}),
            3,
        ),
        // Consecutive prompts before an answer belong to one canonical turn.
        (serde_json::json!({"target":"turns","group_by":"chat"}), 1),
    ] {
        let typed = serde_json::from_value(request).unwrap();
        let query = declarative::compile(&typed, std::time::Duration::from_secs(5)).unwrap();
        let result = store.analyze(&identity, &allowed, &query).await.unwrap();
        assert_eq!(result.rows[0][1], Scalar::Integer(count));
    }
    sqlx::query("INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,tool_name,call_message_id,result_message_id,pairing_status,duration_status,call_execution,result_execution) VALUES($1,$2,'tool','chat','shell','message-0','message-1','paired','measured',$3,$4)")
        .bind(&identity.group_id).bind(&identity.node_id)
        .bind(sqlx::types::Json(serde_json::json!({"duration_ms":100,"duration_source":"provider"})))
        .bind(sqlx::types::Json(serde_json::json!({"duration_ms":200,"duration_source":"provider"})))
        .execute(&store.pool).await.unwrap();
    record_tool_endpoints(&store, &identity).await;
    let turns = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT turn_id FROM messages WHERE id='message-0'"),
        )
        .await
        .unwrap();
    let mut request = query(
        "SELECT duration_ms,pairing_status,tool_name,turn_id,call_message_id,result_message_id FROM tool_calls",
    );
    for (start, end, duration, pairing, name) in [
        (None, None, "200", "paired", Scalar::Text("shell".into())),
        (
            None,
            Some(1500),
            "100",
            "call_only",
            Scalar::Text("shell".into()),
        ),
        (Some(1500), None, "200", "result_only", Scalar::Null),
    ] {
        request.selection = Some(super::QueryScope {
            start,
            end,
            ..Default::default()
        });
        assert_eq!(
            store
                .analyze(&identity, &allowed, &request)
                .await
                .unwrap()
                .rows,
            vec![vec![
                Scalar::Text(duration.into()),
                Scalar::Text(pairing.into()),
                name,
                turns.rows[0][0].clone(),
                if start.is_none() {
                    Scalar::Text("message-0".into())
                } else {
                    Scalar::Null
                },
                if end.is_none() {
                    Scalar::Text("message-1".into())
                } else {
                    Scalar::Null
                },
            ]]
        );
    }
    for selection in [
        QueryScope {
            start: Some(3000),
            ..Default::default()
        },
        QueryScope {
            projects: Some(vec!["another-project".into()]),
            ..Default::default()
        },
        QueryScope {
            turns: Some(Vec::new()),
            ..Default::default()
        },
    ] {
        request.selection = Some(selection);
        assert_eq!(
            store
                .analyze(&identity, &allowed, &request)
                .await
                .unwrap()
                .rows,
            Vec::<Vec<Scalar>>::new()
        );
    }
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_analytics_tool_membership_preserves_source_and_selected_turn() {
    let (store, identity) = fixture().await;
    let peer = Identity {
        node_id: "peer".into(),
        ..identity.clone()
    };
    store.admit(&peer).await.unwrap();
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(&identity, "chat").await.unwrap();
    messages[1].role = crate::role::Role::Assistant;
    messages[2].created_at = Some(3000);
    for (target, duration) in [(&identity, 200), (&peer, 400)] {
        let mut transaction = store.write(target).await.unwrap();
        crate::history::replace_chat(&mut transaction, target, &chat, &messages)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        sqlx::query("INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,tool_name,call_message_id,result_message_id,pairing_status,duration_status,call_execution,result_execution) VALUES($1,$2,'tool','chat','shell','message-0','message-2','paired','measured',$3,$4)")
            .bind(&target.group_id).bind(&target.node_id)
            .bind(sqlx::types::Json(serde_json::json!({"duration_ms":100})))
            .bind(sqlx::types::Json(serde_json::json!({"duration_ms":duration})))
            .execute(&store.pool).await.unwrap();
        record_tool_endpoints(&store, target).await;
    }
    let allowed = [identity.node_id.clone(), peer.node_id.clone()];
    let turns = store.analyze(&identity, &allowed, &query(
        "SELECT source_id,id,turn_id FROM messages WHERE node='analytics' AND id IN ('message-0','message-2') ORDER BY id"
    )).await.unwrap();
    let Scalar::Text(source) = &turns.rows[0][0] else {
        panic!("the fixture has a source identity")
    };
    let selected = turns
        .rows
        .iter()
        .map(|row| {
            let Scalar::Text(turn_id) = &row[2] else {
                panic!("each fixture prompt starts a turn")
            };
            TurnRef {
                source_id: source.clone(),
                chat_id: "chat".into(),
                turn_id: turn_id.clone(),
            }
        })
        .collect::<Vec<_>>();
    assert_ne!(selected[0].turn_id, selected[1].turn_id);
    let mut request = query("SELECT source_id,turn_id,duration_ms,pairing_status FROM tool_calls");
    for (turn, duration, pairing) in [
        (None, "200", "paired"),
        (Some(0), "100", "call_only"),
        (Some(1), "200", "result_only"),
    ] {
        request.selection = Some(QueryScope {
            sources: Some(vec![source.clone()]),
            turns: turn.map(|index| vec![selected[index].clone()]),
            ..Default::default()
        });
        let result = store.analyze(&identity, &allowed, &request).await.unwrap();
        assert_eq!(
            result.rows,
            vec![vec![
                Scalar::Text(source.clone()),
                Scalar::Text(selected[turn.unwrap_or(0)].turn_id.clone()),
                Scalar::Text(duration.into()),
                Scalar::Text(pairing.into()),
            ]]
        );
    }
    request.selection = Some(QueryScope {
        start: Some(3000),
        ..Default::default()
    });
    let result = store.analyze(&identity, &allowed, &request).await.unwrap();
    assert_eq!(result.rows.len(), 2);
    assert_ne!(result.rows[0][0], result.rows[1][0]);
    assert!(
        result
            .rows
            .iter()
            .all(|row| row[3] == Scalar::Text("result_only".into()))
    );
    let primary = result
        .rows
        .iter()
        .find(|row| row[0] == Scalar::Text(source.clone()))
        .unwrap();
    assert_eq!(primary[1], Scalar::Text(selected[1].turn_id.clone()));
    for target in [&identity, &peer] {
        store.retire(target).await.unwrap();
    }
}
