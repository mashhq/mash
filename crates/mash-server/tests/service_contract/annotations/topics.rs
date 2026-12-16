//! Topics through the production server, with the service's installed
//! embedding model (`MASH_TEST_MODELS_DIR`) and the made-up model service:
//! a run's chats' phrases are embedded and grouped into named topics at
//! the run's end, read back on the chat, from the route and from SQL; the
//! next estimate builds nothing; forgetting a chat clears the name its
//! phrases were shown to, and the next run, with no chat to annotate,
//! names it again and nothing else. The chats' choice subjects, spelled
//! differently, are merged into subjects the same way.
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
    reason = "topics and subjects through a run, a read and a forget, in order"
)]
async fn http_topics_are_grouped_named_read_and_renamed_after_a_forget() {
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
    assert!(planned.rebuild && planned.requests > 0);
    assert!(estimate.input_tokens >= planned.input_tokens);
    let run = finished(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Finished, "{:?}", run.message);
    assert_eq!(run.topics_message, None);
    assert!(model.counts.topics.load(Ordering::SeqCst) >= 1);
    // Chapter notes, chat passes and topic requests alike carried the
    // configured effort, in the field a service other than OpenRouter
    // takes, and an allowance of their reply's room and the reasoning limit.
    let asked = model.counts.asked.lock().unwrap().clone();
    for pass in ["chapter", "chat", "topics"] {
        assert!(asked.iter().any(|request| request.pass == pass), "{pass}");
    }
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

    // Six phrases, two subjects to a chat, make two named base topics:
    // one group of two unlike subjects is split.
    let listed = topics(&service).await;
    assert_eq!((listed.status.phrases, listed.status.unplaced), (6, 0));
    assert!(!listed.status.rebuild);
    assert_eq!(listed.topics.len(), 2, "{listed:?}");
    let titles: Vec<String> = listed
        .topics
        .iter()
        .map(|topic| {
            assert_eq!((topic.level, topic.chats, topic.phrases), (0, 3, 3));
            topic.title.clone().unwrap()
        })
        .collect();
    assert!(
        titles.iter().all(|title| title.starts_with("Work on ")),
        "{titles:?}"
    );
    let ids: Vec<String> = listed.topics.iter().map(|topic| topic.id.clone()).collect();
    let read = notes(&service, "alpha").await;
    assert_eq!(read.topics.len(), 2);
    assert!(read.topics.iter().all(|topic| {
        topic.path.len() == 1
            && topic.path[0]
                .title
                .as_ref()
                .is_some_and(|title| titles.contains(title))
    }));
    assert_eq!(
        sql(
            &service,
            "SELECT state,count(*) FROM coverage WHERE field='topic_hierarchy' GROUP BY state"
        )
        .await,
        [vec![Scalar::Text("current".into()), Scalar::Integer(3)]]
    );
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

    // Forgetting a chat whose phrases the name was shown clears it; a run
    // with nothing to annotate names the topic again.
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
    let listed = topics(&service).await;
    assert!(listed.status.rebuild);
    assert!(
        listed
            .topics
            .iter()
            .all(|topic| topic.title.is_none() && topic.chats == 2)
    );
    assert_eq!(listed.status.phrases, 4);
    let requests = model.counts.chats.load(Ordering::SeqCst);
    let rest = [("beta", ""), ("gamma", "")];
    let (estimate, _) = start(&service, &rest).await;
    assert_eq!(estimate.to_annotate, 0);
    assert!(estimate.topics.unwrap().rebuild);
    let run = finished(&service).await.run.unwrap();
    assert_eq!(run.state, RunState::Finished, "{:?}", run.message);
    assert_eq!(model.counts.chats.load(Ordering::SeqCst), requests);
    let listed = topics(&service).await;
    assert!(listed.topics.iter().all(|topic| topic.title.is_some()));
    let kept: Vec<String> = listed.topics.iter().map(|topic| topic.id.clone()).collect();
    assert_eq!(kept, ids, "the topics keep their ids");
    service.cleanup().await;
}
