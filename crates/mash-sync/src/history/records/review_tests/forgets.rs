//! Forgetting the chats that reviews cite, and the records that a pair's
//! reviews name, on two machines at once.
use super::{
    Action, Change, Request, Target, Via, body, candidate, citation, machine, review, reviews,
    save, store,
};

/// Each machine kept the other's candidate through an agent, citing a chat
/// of its own. Forgetting both chats at once moves both machines' record
/// revisions from both transactions: each takes the two machine locks in
/// machine order, so neither is aborted as a deadlock, whichever starts
/// first.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_forgets_of_chats_cited_by_each_others_reviews_do_not_deadlock() {
    let store = store().await;
    for _ in 0..12 {
        let group = crate::history::token().unwrap();
        let laptop = machine(&store, &group, "laptop").await;
        let desktop = machine(&store, &group, "desktop").await;
        let mine = save(&store, &laptop, "mine", candidate("Retry three times")).await;
        let theirs = save(&store, &desktop, "theirs", candidate("Answer briefly")).await;
        let kept = |owner, expected, operation| Request {
            via: Via::Agent,
            evidence: vec![citation("person")],
            ..review(owner, expected, Action::Keep, operation)
        };
        let from_desktop = kept(&laptop, &mine, "keep-mine");
        store.review_record(&desktop, &from_desktop).await.unwrap();
        let from_laptop = kept(&desktop, &theirs, "keep-theirs");
        store.review_record(&laptop, &from_laptop).await.unwrap();
        assert_eq!(reviews(&store, &group).await.len(), 2);
        let revisions = || async {
            sqlx::query_scalar::<_, i64>(
                "SELECT record_revision FROM mash.machines WHERE group_id=$1 ORDER BY node_id",
            )
            .bind(&group)
            .fetch_all(&store.pool)
            .await
            .unwrap()
        };
        let before = revisions().await;

        let (first, second) = tokio::join!(
            store.forget(&laptop, "chat"),
            store.forget(&desktop, "chat")
        );
        assert!(first.unwrap().forgotten);
        assert!(second.unwrap().forgotten);
        assert_eq!(reviews(&store, &group).await, Vec::new());
        let after = revisions().await;
        assert!(after.iter().zip(&before).all(|(now, then)| now > then));
    }
}

/// A pair that may conflict, saved on two machines and settled as both
/// holding, so each machine holds a review naming the other's record. The
/// laptop forgets its record (by itself, or with the chat it cites) while
/// the person says the desktop's holds. Both take the two machine locks in
/// machine order, so neither is aborted as a deadlock, whichever starts
/// first, and no review is left naming the forgotten record.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_a_forget_and_a_review_of_the_same_pair_on_two_machines_do_not_deadlock() {
    let store = store().await;
    for round in 0..12 {
        let group = crate::history::token().unwrap();
        let laptop = machine(&store, &group, "laptop").await;
        let desktop = machine(&store, &group, "desktop").await;
        let spaces = body("Use spaces for indentation in the dashboard");
        let spaces = save(&store, &laptop, "spaces", spaces).await;
        let tabs = body("Use tabs for indentation in the dashboard");
        let tabs = save(&store, &desktop, "tabs", tabs).await;
        let target = |node: &str, expected: &super::Expected| Target {
            node_id: Some(node.into()),
            ..super::other(expected)
        };
        let both = Request {
            related: Some(target("desktop", &tabs)),
            ..review(&laptop, &spaces, Action::BothHold, "both")
        };
        store.review_record(&laptop, &both).await.unwrap();
        assert_eq!(reviews(&store, &group).await.len(), 2);
        let holds = Request {
            related: Some(target("laptop", &spaces)),
            ..review(&desktop, &tabs, Action::Holds, "holds")
        };
        let forget = async {
            if round % 2 == 0 {
                let forget = Change::Forget {
                    expected: spaces.clone(),
                };
                let mutation = super::records::Mutation {
                    operation_id: "forget".into(),
                    change: forget,
                };
                store.mutate_record(&laptop, &mutation).await.map(|_| ())
            } else {
                store.forget(&laptop, "chat").await.map(|_| ())
            }
        };
        let (gone, reviewed) = tokio::join!(forget, store.review_record(&desktop, &holds));
        gone.unwrap();
        // The review either came first, or found the other record gone.
        if let Err(error) = reviewed {
            assert_eq!(error.transaction_abort(), None, "{error:?}");
            assert_ne!(error.error.kind, crate::ErrorKind::Database, "{error:?}");
        }
        let naming: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM mash.record_reviews WHERE group_id=$1 AND related_id=$2",
        )
        .bind(&group)
        .bind(&spaces.id)
        .fetch_one(&store.pool)
        .await
        .unwrap();
        assert_eq!(naming, 0);
    }
}
