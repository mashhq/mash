//! The graph explorer's views in PostgreSQL: `graph_edges` and `graph_nodes`
//! read the links already stored (a chat's project and references, its
//! choices' merged subjects, its topics and their parents) through the
//! scoped relations, so another group sees none of them and forgetting a
//! chat removes its links.
use super::*;

async fn subject_and_topic(
    store: &HistoryStore,
    group: &str,
    kind: TopicKind,
    id: &str,
    title: &str,
) {
    let wanted = store.wanted_topic_phrases(group, kind).await.unwrap();
    let new: Vec<NewPhrase> = wanted
        .iter()
        .map(|key| NewPhrase {
            key: key.clone(),
            vector: vec![1.0, 0.0, 0.0],
            placed: None,
        })
        .collect();
    store
        .sync_topic_phrases(group, kind, "recipe", &[], &new)
        .await
        .unwrap();
    let hierarchy = HierarchyRow {
        version: 1,
        recipe: "recipe".into(),
        parameters: "p".repeat(64),
        prompt_digest: "d".repeat(64),
        model: "fixture/model".into(),
        run_id: None,
        built_at: 5,
        built_phrases: 3,
        input_tokens: 0,
        output_tokens: 0,
    };
    let placed: Vec<(PhraseKey, String, f32)> = wanted
        .iter()
        .map(|key| (key.clone(), id.to_owned(), 0.9))
        .collect();
    let rows = if kind == TopicKind::Topic {
        vec![
            row(TOP, 1, None, Some("Databases"), &[]),
            row(id, 0, Some(TOP), Some(title), &[]),
        ]
    } else {
        vec![row(id, 0, None, Some(title), &[])]
    };
    store
        .replace_topics(group, kind, &hierarchy, &rows, &placed)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
#[expect(
    clippy::too_many_lines,
    reason = "one group's links from writing through forgetting, in order"
)]
async fn postgres_graph_views_read_stored_links_scoped_and_forgotten() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&url, &reader)
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "graph");
    store.admit(&identity).await.unwrap();
    let group = identity.group_id.clone();
    let choice = |subject: &str| Fact {
        claim: Claim::Choice {
            kind: crate::shared::protocol::annotations::ChoiceKind::Technology,
            subject: subject.into(),
        },
        statement: "The person chose it.".into(),
        message_id: "ask".into(),
        quote: "settings".into(),
        sources: vec!["ask#0".into()],
    };
    for (id, subject) in [("one", "pg"), ("two", "PostgreSQL 19")] {
        let mut record = chat();
        record.id = id.into();
        record.repository = Some("Example/Atlas".into());
        record.project = Some("/work/atlas".into());
        let mut asked = message("ask", 0, Role::User);
        asked.chat_id = id.into();
        asked.id = format!("ask-{id}");
        asked.content = format!("see https://github.com/example/atlas/pull/4{}", id.len());
        asked.projection.clone_from(&asked.content);
        let mut transaction = store.write(&identity).await.unwrap();
        replace_chat(&mut transaction, &identity, &record, &[asked])
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        sqlx::query("UPDATE mash.chats SET fingerprint='first' WHERE group_id=$1 AND id=$2")
            .bind(&group)
            .bind(id)
            .execute(&store.pool)
            .await
            .unwrap();
        let facts = [choice(subject), topic("query planning")];
        assert!(
            store
                .keep_annotation(&identity, kept(id, &facts))
                .await
                .unwrap()
        );
    }
    let postgres = "00000000000000a1";
    subject_and_topic(&store, &group, TopicKind::Subject, postgres, "PostgreSQL").await;
    subject_and_topic(&store, &group, TopicKind::Topic, BASE, "Query plans").await;

    let edges = "SELECT relation,from_kind,from_key,to_kind,to_key,detail FROM graph_edges
                 WHERE relation<>'in_project' ORDER BY relation,from_key,to_key";
    assert_eq!(
        rows(&store, &identity, edges).await,
        [
            vec![
                text("choice"),
                text("chat"),
                text("one"),
                text("subject"),
                text(postgres),
                text("technology")
            ],
            vec![
                text("choice"),
                text("chat"),
                text("two"),
                text("subject"),
                text(postgres),
                text("technology")
            ],
            vec![
                text("in_topic"),
                text("chat"),
                text("one"),
                text("topic"),
                text(BASE),
                text("query planning")
            ],
            vec![
                text("in_topic"),
                text("chat"),
                text("two"),
                text("topic"),
                text(BASE),
                text("query planning")
            ],
            vec![
                text("references"),
                text("chat"),
                text("one"),
                text("pull_request"),
                text("github.com/example/atlas#43"),
                text("mentioned")
            ],
            vec![
                text("references"),
                text("chat"),
                text("two"),
                text("pull_request"),
                text("github.com/example/atlas#43"),
                text("mentioned")
            ],
            vec![
                text("within"),
                text("topic"),
                text(BASE),
                text("topic"),
                text(TOP),
                Scalar::Null
            ],
        ]
    );
    // Every chat is in its project, and each link from a chat names its evidence.
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT count(*) AS links,count(DISTINCT to_key) AS projects FROM graph_edges WHERE relation='in_project'"
        )
        .await,
        [vec![Scalar::Integer(2), Scalar::Integer(1)]]
    );
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT count(*) FROM graph_edges WHERE relation='references' AND message_id IS NULL"
        )
        .await,
        [vec![Scalar::Integer(0)]]
    );
    let nodes =
        "SELECT kind,label,chats FROM graph_nodes WHERE kind IN ('subject','topic','pull_request')
                 ORDER BY kind,label";
    assert_eq!(
        rows(&store, &identity, nodes).await,
        [
            vec![
                text("pull_request"),
                text("github.com/example/atlas#43"),
                Scalar::Integer(2)
            ],
            vec![text("subject"), text("PostgreSQL"), Scalar::Integer(2)],
            vec![text("topic"), text("Databases"), Scalar::Integer(2)],
            vec![text("topic"), text("Query plans"), Scalar::Integer(2)],
        ]
    );
    // A query reading links is told how far the derived fields reach.
    let read = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &analytics::Query {
                sql: "SELECT count(*) FROM graph_edges".into(),
                nodes: None,
                selection: None,
                parameters: BTreeMap::new(),
                limits: analytics::Limits::default(),
            },
        )
        .await
        .unwrap();
    let fields: Vec<&str> = read
        .provenance
        .coverage
        .iter()
        .map(|field| field.field.as_str())
        .collect();
    assert!(fields.contains(&"references") && fields.contains(&"subjects"));

    // The service's own reads: the subject's neighbourhood, capped at one
    // chat with the total beyond, the subject itself, and a find by label.
    let served = |sql: &str, parameters: Vec<(&str, Scalar)>| analytics::Query {
        sql: sql.into(),
        nodes: None,
        selection: None,
        parameters: parameters
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
        limits: analytics::Limits::default(),
    };
    let focus = || {
        vec![
            ("kind", text("subject")),
            ("scope", text("")),
            ("key", text(postgres)),
        ]
    };
    let mut around = focus();
    around.push(("limit", Scalar::Integer(1)));
    let neighbours = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &served(analytics::graph::NEIGHBOURHOOD, around),
        )
        .await
        .unwrap();
    assert_eq!(neighbours.rows.len(), 1);
    let row = &neighbours.rows[0];
    assert_eq!(
        (&row[0], &row[2], &row[3], &row[9]),
        (
            &text("choice"),
            &Scalar::Boolean(false),
            &text("chat"),
            &Scalar::Integer(2)
        )
    );
    let itself = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &served(analytics::graph::FOCUS, focus()),
        )
        .await
        .unwrap();
    assert_eq!(itself.rows[0][3], text("PostgreSQL"));
    let found = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &served(
                &analytics::graph::find(&["$kind0".into()], 5),
                vec![("text", text("postg")), ("kind0", text("subject"))],
            ),
        )
        .await
        .unwrap();
    assert_eq!(found.rows.len(), 1);

    // Another group reads none of them.
    let stranger = crate::history::node_identity("another-group", &identity.node_id);
    store.admit(&stranger).await.unwrap();
    assert_eq!(
        rows(&store, &stranger, "SELECT count(*) FROM graph_edges").await,
        [vec![Scalar::Integer(0)]]
    );

    // Forgetting a chat removes its links and what it alone made.
    store.forget(&identity, "one").await.unwrap();
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT count(*) FROM graph_edges WHERE from_key='one' OR to_key='one'"
        )
        .await,
        [vec![Scalar::Integer(0)]]
    );
    assert_eq!(
        rows(&store, &identity, nodes).await[1],
        vec![text("subject"), text("PostgreSQL"), Scalar::Integer(1)]
    );
}
