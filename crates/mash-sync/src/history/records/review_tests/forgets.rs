//! Forgetting the chats that reviews cite, on two machines at once.
use super::{Action, Request, Via, candidate, citation, machine, review, reviews, save, store};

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
