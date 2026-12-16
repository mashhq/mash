//! Annotations in PostgreSQL: kept only for the content they were read at,
//! read back with how they stand, served through the scoped analytical views
//! and the builder, stale once the chat changes, and gone when it is
//! forgotten. Runs record what they planned and spent.
use super::*;
use crate::history::analytics::{self, Scalar, builder};
use crate::history::{
    replace_chat,
    tests::{chat, message},
};
use crate::role::Role;
use crate::shared::protocol::annotations::{ChoiceKind, Goal, Outcome, Run, RunState};
use std::collections::BTreeMap;

fn fact(claim: Claim, message_id: &str) -> Fact {
    Fact {
        claim,
        statement: "The person asked for a quieter settings page.".into(),
        message_id: message_id.into(),
        quote: "settings page".into(),
        sources: Vec::new(),
    }
}

pub(super) fn facts() -> Vec<Fact> {
    vec![
        fact(
            Claim::Goal {
                category: Goal::BuildFeature,
            },
            "ask",
        ),
        fact(
            Claim::Outcome {
                value: Outcome::Done,
            },
            "reply",
        ),
        fact(Claim::Friction, "reply"),
        fact(
            Claim::Choice {
                kind: ChoiceKind::Technology,
                subject: "Svelte".into(),
            },
            "confirm",
        ),
    ]
}

const DIGEST: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

pub(super) fn kept<'a>(
    fingerprint: &'a str,
    outcome: Result<&'a [Fact], (State, &'a str)>,
) -> Kept<'a> {
    Kept {
        chat: "chat",
        annotator: Annotator::ChatFacets,
        annotator_version: 1,
        model: "fixture/model",
        fingerprint,
        prompt_digest: DIGEST,
        run_id: Some("run"),
        outcome,
        input_tokens: Some(1200),
        output_tokens: Some(300),
    }
}

fn query(sql: &str) -> analytics::Query {
    analytics::Query {
        sql: sql.into(),
        nodes: None,
        selection: None,
        parameters: BTreeMap::new(),
        limits: analytics::Limits::default(),
    }
}

pub(super) async fn rows(store: &HistoryStore, identity: &Identity, sql: &str) -> Vec<Vec<Scalar>> {
    store
        .analyze(
            identity,
            std::slice::from_ref(&identity.node_id),
            &query(sql),
        )
        .await
        .unwrap()
        .rows
}

pub(super) async fn fingerprint(store: &HistoryStore, identity: &Identity, value: &str) {
    sqlx::query("UPDATE mash.chats SET fingerprint=$3 WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(value)
        .execute(&store.pool)
        .await
        .unwrap();
}

pub(super) async fn stored(store: &HistoryStore, identity: &Identity) -> (i64, i64) {
    sqlx::query_as(
        "SELECT (SELECT count(*) FROM mash.chat_annotations WHERE group_id=$1),
                (SELECT count(*) FROM mash.chat_annotation_facts WHERE group_id=$1)",
    )
    .bind(&identity.group_id)
    .fetch_one(&store.pool)
    .await
    .unwrap()
}

pub(super) fn text(value: &str) -> Scalar {
    Scalar::Text(value.into())
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
#[expect(
    clippy::too_many_lines,
    reason = "one annotation's whole life, in order"
)]
async fn postgres_annotations_are_kept_read_scoped_stale_and_forgotten() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&url, &reader)
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "annotated");
    store.admit(&identity).await.unwrap();
    let mut ask = message("ask", 0, Role::User);
    ask.projection = "make the settings page quieter".into();
    let mut reply = message("reply", 1, Role::Assistant);
    reply.projection = "Done: the settings page is quieter.".into();
    let mut confirm = message("confirm", 2, Role::User);
    confirm.projection = "yes, keep it in Svelte".into();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat(), &[ask, reply, confirm])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    fingerprint(&store, &identity, "first").await;

    let (read, dialogue) = store
        .chapter_lines(&identity, "chat", 0, 2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(read, "first");
    let shown: Vec<(&str, &str, &str)> = dialogue
        .iter()
        .map(|row| (row.id.as_str(), row.role.as_str(), row.origin.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("ask", "user", "person"),
            ("reply", "assistant", "person"),
            ("confirm", "user", "person")
        ]
    );
    assert!(
        store
            .chapter_lines(&identity, "missing", 0, 2)
            .await
            .unwrap()
            .is_none()
    );

    let wanted = [ChatRef {
        node_id: identity.node_id.clone(),
        chat_id: "chat".into(),
    }];
    let plan = store
        .annotation_plan(
            &identity.group_id,
            &wanted,
            Annotator::ChatFacets,
            1,
            "fixture/model",
        )
        .await
        .unwrap();
    assert_eq!(plan.len(), 1);
    assert_eq!(
        (
            plan[0].person_messages,
            plan[0].lines,
            plan[0].status.as_deref()
        ),
        (2, 3, None)
    );
    assert!(plan[0].characters > 0);

    let facts = facts();
    assert!(
        !store
            .keep_annotation(&identity, kept("changed", Ok(&facts)))
            .await
            .unwrap()
    );
    assert!(
        store
            .keep_annotation(&identity, kept("first", Ok(&facts)))
            .await
            .unwrap()
    );
    // Kept again for the same content, it replaces rather than adds.
    assert!(
        store
            .keep_annotation(&identity, kept("first", Ok(&facts)))
            .await
            .unwrap()
    );
    assert_eq!(stored(&store, &identity).await, (1, 4));
    let annotation = store
        .chat_annotation(&identity, "chat", Annotator::ChatFacets)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(annotation.state, State::Current);
    assert_eq!(annotation.facts, facts);
    let plan = store
        .annotation_plan(
            &identity.group_id,
            &wanted,
            Annotator::ChatFacets,
            1,
            "fixture/model",
        )
        .await
        .unwrap();
    assert_eq!(plan[0].status.as_deref(), Some("ok"));
    let other_model = store
        .annotation_plan(
            &identity.group_id,
            &wanted,
            Annotator::ChatFacets,
            1,
            "other/model",
        )
        .await
        .unwrap();
    assert_eq!(other_model[0].status, None);

    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT state,latest,goal,outcome,friction_count,choice_count FROM annotations"
        )
        .await,
        [vec![
            text("current"),
            Scalar::Boolean(true),
            text("build_feature"),
            text("done"),
            Scalar::Integer(1),
            Scalar::Integer(1)
        ]]
    );
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT facet,value,subject,message_id FROM annotation_facts ORDER BY ordinal"
        )
        .await[3],
        [
            text("choice"),
            text("technology"),
            text("Svelte"),
            text("confirm")
        ]
    );
    let outcomes: builder::Request = serde_json::from_value(serde_json::json!({
        "version": 1, "measures": [{"name": "annotated_chats"}], "group_by": ["outcome"]
    }))
    .unwrap();
    let compiled = builder::compile(&outcomes).unwrap().query;
    let counted = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &compiled,
        )
        .await
        .unwrap()
        .rows;
    assert_eq!(counted, [vec![text("done"), Scalar::Integer(1)]]);
    let choices: builder::Request = serde_json::from_value(serde_json::json!({
        "version": 1, "measures": [{"name": "choices_made"}], "group_by": ["value", "subject"]
    }))
    .unwrap();
    let compiled = builder::compile(&choices).unwrap().query;
    let counted = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &compiled,
        )
        .await
        .unwrap()
        .rows;
    assert_eq!(
        counted,
        [vec![text("technology"), text("Svelte"), Scalar::Integer(1)]]
    );
    let other = crate::history::node_identity("other-group", &identity.node_id);
    for table in ["annotations", "annotation_facts", "annotation_runs"] {
        let sql = format!("SELECT * FROM {table}");
        assert!(
            store
                .analyze(
                    &other,
                    std::slice::from_ref(&identity.node_id),
                    &query(&sql)
                )
                .await
                .unwrap()
                .rows
                .is_empty(),
            "{table}"
        );
    }

    // The chat changes: its annotation reads as stale, and one that fails
    // for the new content becomes the latest without removing the old.
    fingerprint(&store, &identity, "second").await;
    let stale = store
        .chat_annotation(&identity, "chat", Annotator::ChatFacets)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stale.state, State::Stale);
    let failure = kept(
        "second",
        Err((State::Failed, "The reply did not pass Mash's checks.")),
    );
    assert!(store.keep_annotation(&identity, failure).await.unwrap());
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT state,latest FROM annotations ORDER BY written_at,state"
        )
        .await,
        [
            vec![text("stale"), Scalar::Boolean(false)],
            vec![text("failed"), Scalar::Boolean(true)]
        ]
    );
    let failed = store
        .chat_annotation(&identity, "chat", Annotator::ChatFacets)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((failed.state, failed.facts.len()), (State::Failed, 0));

    // A run is recorded, reported as interrupted when nothing runs it, and
    // its spend counted for the month.
    let mut run = Run {
        id: "run".into(),
        state: RunState::Running,
        annotator: Annotator::ChatFacets,
        annotator_version: 1,
        model: "fixture/model".into(),
        service: "example.com".into(),
        started_at: runs::now(),
        finished_at: None,
        planned: 1,
        done: 0,
        failed: 0,
        excluded: 0,
        chapters_planned: 0,
        chapters_done: 0,
        estimated_input_tokens: 4000,
        estimated_output_tokens: 900,
        estimated_cost_usd: Some(0.01),
        input_tokens: 0,
        output_tokens: 0,
        cost_usd: None,
        message: None,
        background: false,
        requests: 0,
        reasoning_tokens: 0,
        charged_cost_usd: None,
        cost_estimated: false,
        over_estimate: false,
        topics_message: None,
    };
    store
        .start_annotation_run(RunRow {
            group_id: &identity.group_id,
            node_id: &identity.node_id,
            requested_by: crate::shared::protocol::annotations::Requester::Agent,
            run: &run,
            prompt_digest: DIGEST,
            scope: serde_json::json!({"chats": 1}),
        })
        .await
        .unwrap();
    let latest = store
        .latest_annotation_run(&identity.group_id, Some("run"), false)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(latest.state, RunState::Running);
    let latest = store
        .latest_annotation_run(&identity.group_id, None, false)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(latest.state, RunState::Interrupted);
    run.state = RunState::Finished;
    run.done = 1;
    run.input_tokens = 1200;
    run.output_tokens = 300;
    run.requests = 2;
    run.reasoning_tokens = 240;
    run.finished_at = Some(runs::now());
    store
        .update_annotation_run(&identity.group_id, &run)
        .await
        .unwrap();
    assert_eq!(
        store
            .latest_annotation_run(&identity.group_id, None, false)
            .await
            .unwrap()
            .unwrap(),
        run
    );
    let spent = store.annotation_spend(&identity.group_id).await.unwrap();
    assert_eq!((spent.input_tokens, spent.output_tokens), (1200, 300));
    // Output per request, reasoning included, from the model's recent runs.
    assert_eq!(
        store
            .output_per_request(&identity.group_id, "fixture/model")
            .await
            .unwrap(),
        Some(150)
    );
    assert_eq!(
        store
            .output_per_request(&identity.group_id, "fixture/other")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT state,chats_done,input_tokens,requested_by FROM annotation_runs"
        )
        .await,
        [vec![
            text("finished"),
            Scalar::Integer(1),
            Scalar::Integer(1200),
            text("agent")
        ]]
    );

    store.forget(&identity, "chat").await.unwrap();
    assert_eq!(stored(&store, &identity).await, (0, 0));
    store.retire(&identity).await.unwrap();
}
