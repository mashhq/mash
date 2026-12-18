//! Annotation refines stored dialogue topics without model naming calls.
//! Choice subjects still merge across spellings and respect forgetting.
use super::*;
use mash_history::history::analytics::{Limits, Query, ResultSet, Scalar};
use mash_protocol::shared::protocol::topics::{Request, Topics};
use std::collections::BTreeMap;

async fn topics(service: &Service) -> Topics {
    service.json("topics", FIRST, &Request::default()).await
}

async fn sql(service: &Service, sql: &str) -> Vec<Vec<Scalar>> {
    let query = Query {
        nodes: None,
        selection: None,
        sql: sql.into(),
        parameters: BTreeMap::new(),
        limits: Limits::default(),
    };
    let result: ResultSet = service.json("analytics/query", FIRST, &query).await;
    result.rows
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant, and MASH_TEST_MODELS_DIR"]
#[expect(
    clippy::too_many_lines,
    reason = "annotation cost, subject reads and forgetting share one run fixture"
)]
async fn http_annotation_merges_subjects_without_paying_to_name_dialogue_topics() {
    assert!(
        std::env::var_os("MASH_TEST_MODELS_DIR").is_some(),
        "set MASH_TEST_MODELS_DIR to installed models"
    );
    let model = fake::fake(Duration::from_millis(20), None, 1_000).await;
    // With a configured effort, which every request carries.
    let configured = table(&model.base, 2, None).replace(
        "model='fixture/model'\n",
        "model='fixture/model'\nreasoning_effort='low'\n",
    );
    let service = Service::with_table(&configured);
    let chats = [
        ("alpha", "SUBJECT=pg"),
        ("beta", "SUBJECT=Postgres"),
        ("gamma", "SUBJECT=Redis"),
    ];
    seed(&service, &chats).await;
    let (estimate, _) = start(&service, &chats).await;
    let planned = estimate.topics.clone().unwrap();
    assert!(planned.unavailable.is_none(), "{:?}", planned.unavailable);
    assert!(!planned.rebuild);
    assert_eq!((planned.requests, planned.input_tokens), (0, 0));
    assert!(
        estimate
            .subjects
            .as_ref()
            .is_some_and(|subjects| subjects.rebuild)
    );
    let run = finished(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Finished, "{:?}", run.message);
    assert_eq!(run.topics_message, None);
    // Chapter notes, chat passes and subject requests carry the
    // configured effort, in the field a service other than OpenRouter
    // takes, and an allowance of their reply's room and the reasoning limit.
    let asked = model.counts.asked.lock().unwrap().clone();
    for pass in ["chapter", "chat", "subjects"] {
        assert!(asked.iter().any(|request| request.pass == pass), "{pass}");
    }
    assert!(!asked.iter().any(|request| request.pass == "topics"));
    for request in &asked {
        assert_eq!(
            request.reasoning_effort.as_deref(),
            Some("low"),
            "{request:?}"
        );
        assert!(request.reasoning.is_none(), "{request:?}");
        assert!(
            request
                .max_tokens
                .is_some_and(|tokens| tokens > 2_000 && tokens < 16_000)
        );
    }

    let listed = topics(&service).await;
    let read = notes(&service, "alpha").await;
    // The choices' subjects: two spellings of one database, and another.
    assert_eq!(
        listed
            .subjects
            .iter()
            .map(|subject| (
                subject.title.clone().unwrap(),
                subject.chats,
                subject.variants.clone()
            ))
            .collect::<Vec<_>>(),
        [
            (
                "PostgreSQL".to_owned(),
                2,
                vec!["Postgres".to_owned(), "pg".to_owned()]
            ),
            ("Redis".to_owned(), 1, vec!["Redis".to_owned()]),
        ]
    );
    assert_eq!(read.subjects.len(), 1);
    assert_eq!(read.subjects[0].title.as_deref(), Some("PostgreSQL"));
    assert_eq!(
        sql(
            &service,
            "SELECT state,count(*) FROM coverage WHERE field='subjects' GROUP BY state"
        )
        .await,
        [vec![Scalar::Text("current".into()), Scalar::Integer(3)]]
    );

    // Nothing has changed: the next estimate builds nothing.
    let again: Estimate = service
        .json("annotations/estimate", FIRST, &selection(&chats))
        .await;
    let topics_again = again.topics.unwrap();
    assert!(!topics_again.rebuild);
    assert_eq!((topics_again.input_tokens, again.to_annotate), (0, 0));

    let forgotten: mash_protocol::shared::protocol::ForgetResult = service
        .json(
            "forget",
            FIRST,
            &mash_protocol::shared::protocol::Forget {
                id: "alpha".into(),
                node_id: None,
            },
        )
        .await;
    assert!(forgotten.forgotten);
    let requests = model.counts.chats.load(Ordering::SeqCst);
    let rest = [("beta", ""), ("gamma", "")];
    let (estimate, _) = start(&service, &rest).await;
    assert_eq!(estimate.to_annotate, 0);
    assert_eq!(estimate.topics.unwrap().requests, 0);
    let run = finished(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Finished, "{:?}", run.message);
    assert_eq!(model.counts.chats.load(Ordering::SeqCst), requests);
    let remaining = topics(&service).await;
    assert_eq!(
        remaining
            .subjects
            .iter()
            .map(|subject| subject.chats)
            .sum::<u64>(),
        2
    );
    assert!(
        !model
            .counts
            .asked
            .lock()
            .unwrap()
            .iter()
            .any(|request| request.pass == "topics")
    );
    service.cleanup().await;
}
