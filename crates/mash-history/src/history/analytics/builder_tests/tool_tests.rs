use super::super::{
    QueryScope, Scalar,
    tests::{fixture, query, record_tool_endpoints},
};
use super::postgres_tests::{request, run};
use serde_json::json;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_tool_outcome_respects_status_exit_and_scope() {
    let (store, identity) = fixture().await;
    sqlx::query(
        "INSERT INTO mash.tool_activity
           (group_id,node_id,id,chat_id,tool_name,call_message_id,result_message_id,
            pairing_status,duration_status,result_execution,exit_status)
         SELECT $1,$2,id,'chat','shell','message-0','message-1',pairing,'missing',
                jsonb_build_object('status', status),exit_code
           FROM (VALUES
              ('ambiguous','failed',1,'ambiguous'),
              ('cancelled','canceled',NULL,'paired'),
              ('exit-failure','completed',7,'paired'),
              ('exit-success',NULL,0,'paired'),
              ('status-failure','timed_out',0,'paired'),
              ('status-success','ok',NULL,'paired'),
              ('unfinished','running',NULL,'paired'),
              ('unknown',NULL,NULL,'paired')
           ) AS examples(id,status,exit_code,pairing)",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&store.pool)
    .await
    .unwrap();
    record_tool_endpoints(&store, &identity).await;

    let nodes = [identity.node_id.clone()];
    let mut request = query("SELECT id,outcome FROM tool_calls ORDER BY id");
    let actual = store.analyze(&identity, &nodes, &request).await.unwrap();
    let expected = [
        ("ambiguous", None),
        ("cancelled", Some("cancelled")),
        ("exit-failure", Some("failed")),
        ("exit-success", Some("succeeded")),
        ("status-failure", Some("failed")),
        ("status-success", Some("succeeded")),
        ("unfinished", None),
        ("unknown", None),
    ];
    assert_eq!(
        actual.rows,
        expected.map(|(id, outcome)| vec![
            Scalar::Text(id.into()),
            outcome.map_or(Scalar::Null, |value| Scalar::Text(value.into())),
        ])
    );

    request.selection = Some(QueryScope {
        end: Some(1_500),
        ..Default::default()
    });
    let call_only = store.analyze(&identity, &nodes, &request).await.unwrap();
    assert_eq!(call_only.rows.len(), expected.len());
    assert!(call_only.rows.iter().all(|row| row[1] == Scalar::Null));
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_tool_evidence_preserves_measured_and_missing_populations() {
    let (store, identity) = fixture().await;
    sqlx::query("INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,tool_name,call_message_id,result_message_id,pairing_status,duration_status,call_execution,result_execution) VALUES($1,$2,'measured','chat','shell','message-0','message-1','paired','measured',$3,$4),($1,$2,'missing','chat','shell','message-0',NULL,'call_only','missing',NULL,NULL)")
        .bind(&identity.group_id).bind(&identity.node_id)
        .bind(sqlx::types::Json(json!({"duration_ms":100,"duration_source":"provider"})))
        .bind(sqlx::types::Json(json!({"duration_ms":200,"duration_source":"provider"})))
        .execute(&store.pool).await.unwrap();
    super::super::tests::record_tool_endpoints(&store, &identity).await;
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

/// The Usage charts' tool runtime is these measures. A duration estimated from
/// message timestamps is a tool call, and is neither measured nor averaged.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_measured_tool_runtime_excludes_derived_durations() {
    let (store, identity) = fixture().await;
    // The second row is as a build before derived durations stored it.
    sqlx::query("INSERT INTO mash.tool_activity(group_id,node_id,id,chat_id,tool_name,call_message_id,result_message_id,pairing_status,duration_status,result_execution) VALUES($1,$2,'measured','chat','shell','message-0','message-1','paired','measured',$3),($1,$2,'derived','chat','shell','message-0','message-1','paired','missing',NULL)")
        .bind(&identity.group_id).bind(&identity.node_id)
        .bind(sqlx::types::Json(json!({"duration_ms":200,"duration_source":"provider"})))
        .execute(&store.pool).await.unwrap();
    super::super::tests::record_tool_endpoints(&store, &identity).await;
    let measures = json!([
        {"name":"tool_calls"},{"name":"measured_tool_calls"},
        {"name":"tool_duration_mean_ms","alias":"mean_ms"},
        {"name":"tool_duration_p95_ms","alias":"p95_ms"}
    ]);
    let all = run(
        &store,
        &identity,
        &request(json!({"version":1,"measures":measures,"group_by":["tool_name"]})),
    )
    .await;
    assert_eq!(
        all.rows,
        vec![vec![
            Scalar::Text("shell".into()),
            Scalar::Integer(2),
            Scalar::Integer(1),
            Scalar::Number(200.0),
            Scalar::Number(200.0)
        ]]
    );
    let by_status = run(
        &store,
        &identity,
        &request(json!({
            "version":1,"measures":measures,"group_by":["duration_status"],
            "order_by":[{"field":"duration_status"}]
        })),
    )
    .await;
    assert_eq!(
        by_status.rows,
        vec![
            vec![
                Scalar::Text("derived".into()),
                Scalar::Integer(1),
                Scalar::Integer(0),
                Scalar::Null,
                Scalar::Null
            ],
            vec![
                Scalar::Text("measured".into()),
                Scalar::Integer(1),
                Scalar::Integer(1),
                Scalar::Number(200.0),
                Scalar::Number(200.0)
            ],
        ]
    );
    // The row itself carries the estimate, named as one.
    let rows = run(
        &store,
        &identity,
        &request(json!({
            "version":1,"grain":"tool_calls","select":["duration_status","duration_ms","derived_duration_ms"],
            "order_by":[{"field":"duration_status"}],"limit":10
        })),
    )
    .await;
    assert_eq!(rows.rows[0][0], Scalar::Text("derived".into()));
    assert_eq!(rows.rows[0][1], Scalar::Null);
    assert!((super::postgres_tests::number(&rows.rows[0][2]) - 1000.0).abs() < f64::EPSILON);
    assert_eq!(rows.rows[1][0], Scalar::Text("measured".into()));
    assert!((super::postgres_tests::number(&rows.rows[1][1]) - 200.0).abs() < f64::EPSILON);
    assert_eq!(rows.rows[1][2], Scalar::Null);
    store.retire(&identity).await.unwrap();
}
