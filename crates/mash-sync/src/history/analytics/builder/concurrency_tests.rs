use super::super::{Scalar, tests::fixture};
use super::postgres_tests::{request, run};
use serde_json::json;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_two_readers_observe_committed_ingestion_revisions() {
    let (store, identity) = fixture().await;
    let query = request(json!({"version":1,"measures":[{"name":"prompts"}]}));
    let before = run(&store, &identity, &query).await;
    assert_eq!(before.rows, vec![vec![Scalar::Integer(2)]]);
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(&identity, "chat").await.unwrap();
    let mut added = messages[0].clone();
    added.id = "new-event".into();
    added.ordinal = 3;
    added.created_at = Some(3000);
    messages.push(added);
    let start = tokio::sync::Barrier::new(3);
    let reader = || async {
        start.wait().await;
        run(&store, &identity, &query).await
    };
    let writer = async {
        start.wait().await;
        let mut transaction = store.write(&identity).await.unwrap();
        crate::history::replace_chat(&mut transaction, &identity, &chat, &messages)
            .await
            .unwrap();
        // Ingestion advances the machine's revision with the history it
        // commits; this writer stands in for it.
        sqlx::query(
            "UPDATE mash.machines SET revision=revision+1 WHERE group_id=$1 AND node_id=$2",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&mut *transaction)
        .await
        .unwrap();
        transaction.commit().await.unwrap();
    };
    let (first, second, ()) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        tokio::join!(reader(), reader(), writer)
    })
    .await
    .unwrap();
    let after = run(&store, &identity, &query).await;
    assert_eq!(after.rows, vec![vec![Scalar::Integer(3)]]);
    assert_ne!(
        before.provenance.source_revision,
        after.provenance.source_revision
    );
    for read in [first, second] {
        let expected = if read.provenance.source_revision == before.provenance.source_revision {
            &before
        } else {
            assert_eq!(
                read.provenance.source_revision,
                after.provenance.source_revision
            );
            &after
        };
        assert_eq!(read.rows, expected.rows);
        assert!(!read.truncated);
        assert_eq!(read.provenance.sources.len(), 1);
    }
    store.retire(&identity).await.unwrap();
}
