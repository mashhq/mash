//! A chat's summary written over chapter notes is kept sentence by sentence
//! with the note items each rests on, replaced with its summary and
//! forgotten with the chat.
use super::*;
use crate::history::{
    KeptNames, replace_chat,
    tests::{chat, message},
};
use crate::role::Role;
use crate::shared::protocol::annotations::SummarySentence;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn postgres_a_cited_summary_is_kept_replaced_and_forgotten_with_its_chat() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let store = HistoryStore::open(&url).await.unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "summary");
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[
            message("ask", 0, Role::User),
            message("reply", 1, Role::Assistant),
        ],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    let fingerprint: String =
        sqlx::query_scalar("SELECT fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    let outline = "0".repeat(64);
    let sentences = [
        SummarySentence {
            statement: "The person asked for the fixture change.".into(),
            sources: vec!["ask#0".into()],
        },
        SummarySentence {
            statement: "The change was made and checked.".into(),
            sources: vec!["ask#1".into(), "ask#2".into()],
        },
    ];
    let keep = |sentences: &'static [SummarySentence]| KeptNames {
        fingerprint: &fingerprint,
        outline: &outline,
        summary: "The person asked for the fixture change. The change was made and checked.",
        sentences,
        names: &[],
    };
    let sentences: &'static [SummarySentence] = Box::leak(Box::new(sentences));
    assert!(
        store
            .keep_chapter_names(&identity, "chat", keep(sentences))
            .await
            .unwrap()
    );
    let stored = store.chapter_names(&identity, "chat").await.unwrap();
    assert_eq!(stored.sentences, sentences);
    // Written again without sentences (as Mashy writes it), none are left.
    assert!(
        store
            .keep_chapter_names(&identity, "chat", keep(&[]))
            .await
            .unwrap()
    );
    let left = store.chapter_names(&identity, "chat").await.unwrap();
    assert_eq!(left.sentences.len(), 0);
    assert!(
        store
            .keep_chapter_names(&identity, "chat", keep(sentences))
            .await
            .unwrap()
    );
    store.forget(&identity, "chat").await.unwrap();
    for (table, count) in [
        (
            "sentences",
            "SELECT count(*) FROM mash.chapter_summary_sentences WHERE group_id=$1 AND node_id=$2",
        ),
        (
            "summaries",
            "SELECT count(*) FROM mash.chapter_summaries WHERE group_id=$1 AND node_id=$2",
        ),
        (
            "names",
            "SELECT count(*) FROM mash.chapter_names WHERE group_id=$1 AND node_id=$2",
        ),
    ] {
        let left: i64 = sqlx::query_scalar(count)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(left, 0, "{table}");
    }
}
