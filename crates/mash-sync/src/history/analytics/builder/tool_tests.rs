use super::super::{QueryScope, Scalar, tests::fixture};
use super::postgres_tests::{request, run};
use serde_json::json;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_tool_evidence_preserves_measured_and_missing_populations() {
    let (store, identity) = fixture().await;
    sqlx::query("INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,tool_name,call_message_id,result_message_id,pairing_status,duration_status,call_execution,result_execution) VALUES($1,$2,'measured','chat','shell','message-0','message-1','paired','measured',$3,$4),($1,$2,'missing','chat','shell','message-0',NULL,'call_only','missing',NULL,NULL)")
        .bind(&identity.group_id).bind(&identity.node_id)
        .bind(sqlx::types::Json(json!({"duration_ms":100,"duration_source":"provider"})))
        .bind(sqlx::types::Json(json!({"duration_ms":200,"duration_source":"provider"})))
        .execute(&store.pool).await.unwrap();
    let mut query = request(json!({
        "version":1,"measures":[{"name":"tool_calls"},{"name":"measured_tool_calls"},{"name":"tool_duration_mean_ms","alias":"mean_ms"}],
        "group_by":["tool_name"]
    }));
    let all = run(&store, &identity, &query).await;
    assert_eq!(
        all.rows,
        vec![vec![
            Scalar::Text("shell".into()),
            Scalar::Integer(2),
            Scalar::Integer(1),
            Scalar::Number(200.0)
        ]]
    );
    query.evidence = Some(super::Evidence {
        limit: 100,
        measures: vec!["mean_ms".into()],
    });
    let measured = run(&store, &identity, &query).await;
    assert_eq!(measured.rows.len(), 1);
    assert_eq!(measured.rows[0][6], Scalar::Integer(1));
    query.evidence.as_mut().unwrap().measures = vec!["tool_calls".into()];
    let complete = run(&store, &identity, &query).await;
    assert_eq!(complete.rows[0][6], Scalar::Integer(2));
    for (start, end, expected) in [(None, Some(1500), 100.0), (Some(1500), None, 200.0)] {
        query.evidence = None;
        query.selection = Some(QueryScope {
            start,
            end,
            ..Default::default()
        });
        let selected = run(&store, &identity, &query).await;
        assert_eq!(selected.rows[0][3], Scalar::Number(expected));
        query.evidence = Some(super::Evidence {
            limit: 100,
            measures: vec!["mean_ms".into()],
        });
        assert_eq!(
            run(&store, &identity, &query).await.rows[0][6],
            Scalar::Integer(1)
        );
    }
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_row_limit_evidence_tracks_only_selected_events() {
    let (store, identity) = fixture().await;
    let query = request(json!({
        "version":1,"grain":"messages","select":["message_id"],
        "order_by":[{"field":"message_id"}],"limit":1,
        "evidence":{"limit":100}
    }));
    let result = run(&store, &identity, &query).await;
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0][6], Scalar::Integer(1));
    store.retire(&identity).await.unwrap();
}
