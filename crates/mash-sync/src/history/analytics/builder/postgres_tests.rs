use super::super::{ResultSet, Scalar, tests::fixture};
use super::{Request, compile};
use crate::{history::HistoryStore, shared::server::Identity};
use serde_json::json;

pub(super) fn request(value: serde_json::Value) -> Request {
    serde_json::from_value(value).unwrap()
}

pub(super) async fn run(store: &HistoryStore, identity: &Identity, request: &Request) -> ResultSet {
    let query = compile(request).unwrap().query;
    store
        .analyze(identity, &[identity.node_id.clone(), "peer".into()], &query)
        .await
        .unwrap()
}

pub(super) fn number(value: &Scalar) -> f64 {
    match value {
        Scalar::Integer(value) => value.to_string().parse().unwrap(),
        Scalar::Number(value) => *value,
        Scalar::Text(value) => value.parse().unwrap(),
        _ => panic!("expected a number, got {value:?}"),
    }
}

async fn duplicate_source(store: &HistoryStore, identity: &Identity) -> Identity {
    let peer = Identity {
        node_id: "peer".into(),
        ..identity.clone()
    };
    store.admit(&peer).await.unwrap();
    let original_chat = store.chat(identity, "chat").await.unwrap().unwrap();
    let original_messages = store.chat_messages(identity, "chat").await.unwrap();
    for (target, lengths) in [(identity, [1, 3, 0]), (&peer, [5, 7, 0])] {
        let mut chat = original_chat.clone();
        if target.node_id == "peer" {
            chat.provider = crate::provider::Provider::ClaudeCode;
        }
        let mut messages = original_messages.clone();
        for (index, message) in messages.iter_mut().enumerate() {
            message.content = "x".repeat(lengths[index]);
            message.projection.clone_from(&message.content);
            if index == 1 {
                message.role = crate::role::Role::Assistant;
            }
        }
        let mut transaction = store.write(target).await.unwrap();
        crate::history::replace_chat(&mut transaction, target, &chat, &messages)
            .await
            .unwrap();
        transaction.commit().await.unwrap();
    }
    peer
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_duplicate_sources_and_generic_aggregates() {
    let (store, identity) = fixture().await;
    let peer = duplicate_source(&store, &identity).await;
    let aggregates = request(json!({
        "version": 1, "grain": "messages", "aggregates": [
            {"op":"count_distinct","field":"chat_id","alias":"chats"},
            {"op":"count_distinct","field":"message_id","alias":"messages"},
            {"op":"sum","field":"dialogue_characters","alias":"characters"},
            {"op":"mean","field":"dialogue_characters","alias":"mean"},
            {"op":"min","field":"dialogue_characters","alias":"minimum"},
            {"op":"max","field":"dialogue_characters","alias":"maximum"},
            {"op":"percentile","field":"dialogue_characters","alias":"median","percentile":0.5}
        ]
    }));
    let result = run(&store, &identity, &aggregates).await;
    let values = result.rows[0].iter().map(number).collect::<Vec<_>>();
    assert_eq!(values, vec![2.0, 6.0, 16.0, 16.0 / 6.0, 0.0, 7.0, 2.0]);
    assert!(!result.truncated);
    assert_eq!(result.provenance.sources.len(), 2);
    let nulls = run(
        &store,
        &identity,
        &request(json!({
            "version":1,"grain":"messages","group_by":["agent"],
            "aggregates":[
                {"op":"count","field":"model_id","alias":"known"},
                {"op":"min","field":"model_id","alias":"first_model"}
            ],"order_by":[{"field":"agent"}]
        })),
    )
    .await;
    assert_eq!(nulls.rows.len(), 2);
    for row in nulls.rows {
        assert_eq!(row[1..], [Scalar::Integer(0), Scalar::Null]);
    }
    store.retire(&peer).await.unwrap();
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_population_ratio_evidence_and_scoping() {
    let (store, identity) = fixture().await;
    let peer = duplicate_source(&store, &identity).await;
    let mut query = request(json!({
        "version":1,"measures":[{"name":"prompts"},{"name":"responses"}],
        "group_by":["agent"],"order_by":[{"field":"agent"}],
        "calculations":[
            {"alias":"share","expression":{"op":"divide","left":{"op":"alias","name":"prompts"},"right":{"op":"total","name":"prompts"}}},
            {"alias":"zero","expression":{"op":"divide","left":{"op":"alias","name":"prompts"},"right":{"op":"literal","value":0}}}
        ]
    }));
    let result = run(&store, &identity, &query).await;
    assert_eq!(result.rows.len(), 2);
    for row in &result.rows {
        assert_eq!(row[1..3], [Scalar::Integer(1), Scalar::Integer(1)]);
        assert_eq!(number(&row[3]), 0.5);
        assert_eq!(row[4], Scalar::Null);
    }
    query.evidence = Some(super::Evidence {
        limit: 100,
        measures: vec!["prompts".into()],
    });
    let evidence = run(&store, &identity, &query).await;
    assert_eq!(evidence.rows.len(), 2);
    assert_ne!(evidence.rows[0][0], evidence.rows[1][0]);
    for row in evidence.rows {
        assert_eq!(row[1], Scalar::Text("chat".into()));
        assert_eq!(row[6], Scalar::Integer(1));
    }
    query.evidence = None;
    query.nodes = Some(vec![identity.node_id.clone()]);
    query.selection = Some(super::super::QueryScope {
        start: Some(1000),
        end: Some(2000),
        ..Default::default()
    });
    let selected = run(&store, &identity, &query).await;
    assert_eq!(selected.rows.len(), 1);
    assert_eq!(
        selected.rows[0][1..3],
        [Scalar::Integer(1), Scalar::Integer(0)]
    );
    assert_eq!(selected.provenance.excluded_undated_messages, 1);
    query.nodes = Some(vec!["unauthorized".into()]);
    assert!(
        store
            .analyze(
                &identity,
                std::slice::from_ref(&identity.node_id),
                &compile(&query).unwrap().query
            )
            .await
            .is_err()
    );
    store.retire(&peer).await.unwrap();
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_limit_says_when_rows_were_left_out() {
    let (store, identity) = fixture().await;
    let nodes = [identity.node_id.clone()];
    let ask = async |limit: u32, max_rows: u32| {
        let request = request(json!({
            "version": 1, "measures": [{"name": "prompts"}], "group_by": ["message_id"],
            "order_by": [{"field": "message_id"}], "limit": limit,
            "limits": {"max_rows": max_rows}
        }));
        store
            .analyze_builder(&identity, &nodes, request)
            .await
            .unwrap()
    };
    let reached = |response: &super::super::BuilderResponse| {
        response
            .advice
            .iter()
            .any(|advice| advice.code == "limit_reached")
    };
    // Two dated prompts, one per message.
    let all = ask(2, 1000).await;
    assert_eq!(all.result.rows.len(), 2);
    assert!(!reached(&all) && !all.result.truncated);
    let first = ask(1, 1000).await;
    assert_eq!(first.result.rows, all.result.rows[..1]);
    assert!(reached(&first) && !first.result.truncated);
    // Provenance names the request as written, which /inspect also shows.
    assert!(
        first
            .result
            .provenance
            .parameters
            .values()
            .all(|value| *value != Scalar::Integer(2))
    );
    let roomy = ask(3, 1000).await;
    assert_eq!(roomy.result.rows, all.result.rows);
    assert!(!reached(&roomy) && !roomy.result.truncated);
    // A row cap equal to the limit cuts only the extra row: nothing asked for is missing.
    let capped = ask(1, 1).await;
    assert_eq!(capped.result.rows, first.result.rows);
    assert!(reached(&capped) && !capped.result.truncated);
    let exact = ask(2, 2).await;
    assert!(!reached(&exact) && !exact.result.truncated);
    let safety = ask(2, 1).await;
    assert_eq!(safety.result.rows, first.result.rows);
    assert!(!reached(&safety) && safety.result.truncated);
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_time_zones_agree_with_the_database() {
    use sqlx::Connection;
    let (store, identity) = fixture().await;
    let nodes = [identity.node_id.clone()];
    let bucketed = |timezone: &str| {
        request(json!({
            "version": 1, "measures": [{"name": "prompts"}], "group_by": [
                {"kind":"time","field":"created_at","bucket":"day","timezone":timezone,"alias":"day"}
            ]
        }))
    };
    let error = store
        .analyze_builder(&identity, &nodes, bucketed("Mars/Olympus"))
        .await
        .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::Usage);
    assert!(
        error
            .error
            .message
            .starts_with("unknown time zone \"Mars/Olympus\"")
    );
    // Every zone the bundled list accepts must be one the database knows,
    // or an accepted request would fail there instead.
    let mut connection =
        sqlx::PgConnection::connect(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
            .await
            .unwrap();
    let known: std::collections::BTreeSet<String> =
        sqlx::query_scalar("SELECT lower(name) FROM pg_timezone_names")
            .fetch_all(&mut connection)
            .await
            .unwrap()
            .into_iter()
            .collect();
    let unknown = jiff::tz::db()
        .available()
        .map(|name| name.as_str().to_owned())
        .filter(|name| !known.contains(&name.to_lowercase()))
        .collect::<Vec<_>>();
    assert!(unknown.is_empty(), "{unknown:?}");
    for zone in [
        "UTC",
        "europe/berlin",
        "America/Argentina/Buenos_Aires",
        "Etc/GMT+3",
    ] {
        let response = store
            .analyze_builder(&identity, &nodes, bucketed(zone))
            .await
            .unwrap();
        assert_eq!(response.result.rows.len(), 1, "{zone}");
    }
    store.retire(&identity).await.unwrap();
}
