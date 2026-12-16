//! Subjects in PostgreSQL: choice subjects spelled differently kept apart
//! from topic phrases, merged into one subject, read through the scoped
//! views and coverage, and forgotten with a chat.
use super::*;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
#[expect(
    clippy::too_many_lines,
    reason = "one group's subjects through their whole life, in order"
)]
async fn postgres_subject_spellings_merge_into_one_subject_read_scoped() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&url, &reader)
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "subjects");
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
    for (id, subject) in [("one", "pg"), ("two", "PostgreSQL 19"), ("three", "Redis")] {
        let mut record = chat();
        record.id = id.into();
        let mut asked = message("ask", 0, Role::User);
        asked.chat_id = id.into();
        asked.id = format!("ask-{id}");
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
        let facts = [choice(subject), topic("anything at all")];
        assert!(
            store
                .keep_annotation(&identity, kept(id, &facts))
                .await
                .unwrap()
        );
    }
    let wanted = store
        .wanted_topic_phrases(&group, TopicKind::Subject)
        .await
        .unwrap();
    assert_eq!(wanted.len(), 3);
    let new: Vec<NewPhrase> = wanted
        .iter()
        .map(|key| NewPhrase {
            key: key.clone(),
            vector: vec![1.0, 0.0],
            placed: None,
        })
        .collect();
    store
        .sync_topic_phrases(&group, TopicKind::Subject, "recipe", &[], &new)
        .await
        .unwrap();
    // Topics and subjects are kept apart.
    assert_eq!(
        store
            .stored_topics(&group, TopicKind::Topic, false)
            .await
            .unwrap()
            .phrases
            .len(),
        0
    );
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
    let postgres = "00000000000000a1";
    let redis = "00000000000000a2";
    let placed: Vec<(PhraseKey, String, f32)> = wanted
        .iter()
        .map(|key| {
            let id = if key.phrase == "Redis" {
                redis
            } else {
                postgres
            };
            (key.clone(), id.to_owned(), 0.9)
        })
        .collect();
    store
        .replace_topics(
            &group,
            TopicKind::Subject,
            &hierarchy,
            &[
                row(postgres, 0, None, Some("PostgreSQL"), &[]),
                row(redis, 0, None, Some("Redis"), &[]),
            ],
            &placed,
        )
        .await
        .unwrap();
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT subject,chats,mentions,variants FROM subjects ORDER BY subject"
        )
        .await,
        [
            vec![
                text("PostgreSQL"),
                Scalar::Integer(2),
                Scalar::Integer(2),
                text("PostgreSQL 19 | pg")
            ],
            vec![
                text("Redis"),
                Scalar::Integer(1),
                Scalar::Integer(1),
                text("Redis")
            ],
        ]
    );
    let counted: builder::Request = serde_json::from_value(serde_json::json!({
        "version": 1, "grain": "chat_subjects", "measures": [{"name": "subject_chats"}],
        "group_by": ["subject"], "order_by": [{"field": "subject"}]
    }))
    .unwrap();
    let compiled = builder::compile(&counted).unwrap().query;
    let counted = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &compiled,
        )
        .await
        .unwrap();
    assert_eq!(
        counted.rows,
        [
            vec![text("PostgreSQL"), Scalar::Integer(2)],
            vec![text("Redis"), Scalar::Integer(1)]
        ]
    );
    assert!(
        counted
            .provenance
            .coverage
            .iter()
            .any(|field| field.field == "subjects")
    );
    let narrowed = analytics::Query {
        sql: "SELECT id FROM chats ORDER BY id".into(),
        nodes: None,
        selection: Some(analytics::QueryScope {
            subjects: Some(vec![postgres.into()]),
            ..analytics::QueryScope::default()
        }),
        parameters: BTreeMap::new(),
        limits: analytics::Limits::default(),
    };
    let selected = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &narrowed,
        )
        .await
        .unwrap();
    assert_eq!(selected.rows, [vec![text("one")], vec![text("two")]]);
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT state,count(*) FROM coverage WHERE field='subjects' GROUP BY state"
        )
        .await,
        [vec![text("current"), Scalar::Integer(3)]]
    );
    assert_eq!(
        rows(&store, &identity, "SELECT count(*) FROM topics").await,
        [vec![Scalar::Integer(0)]]
    );
    let subjects = store
        .chat_subjects(&group, &identity.node_id, "one")
        .await
        .unwrap();
    assert_eq!(subjects.len(), 1);
    assert_eq!(subjects[0].title.as_deref(), Some("PostgreSQL"));
    store.forget(&identity, "one").await.unwrap();
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT chats,variants FROM subjects WHERE subject='PostgreSQL'"
        )
        .await,
        [vec![Scalar::Integer(1), text("PostgreSQL 19")]]
    );
}
