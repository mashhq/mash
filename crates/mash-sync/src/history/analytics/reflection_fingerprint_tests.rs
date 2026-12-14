//! The reflection fingerprint runs as any query does, read-only under the
//! restricted reader, and changes with everything a period's facts read.
use super::{QueryScope, REFLECTION_FINGERPRINT, Scalar, sql, tests::fixture};
use crate::{
    history::{HistoryStore, replace_chat},
    shared::{protocol::MessageRecord, server::Identity},
};
use std::collections::BTreeMap;

/// The fixture's chat has prompts at 1000 and 2000 ms and an undated one.
const PERIOD: (i64, i64) = (500, 2500);
/// A second machine of the fixture's group, read with it.
const OTHER: &str = "other";

async fn fingerprint(store: &HistoryStore, identity: &Identity) -> (Vec<Scalar>, u64) {
    let request = super::Query {
        nodes: None,
        selection: Some(QueryScope {
            start: Some(PERIOD.0),
            end: Some(PERIOD.1),
            ..QueryScope::default()
        }),
        sql: REFLECTION_FINGERPRINT.into(),
        parameters: BTreeMap::new(),
        limits: super::Limits::default(),
    };
    let mut result = store
        .analyze(
            identity,
            &[identity.node_id.clone(), OTHER.into()],
            &request,
        )
        .await
        .unwrap();
    assert_eq!(result.rows.len(), 1);
    (
        result.rows.pop().unwrap(),
        result.provenance.excluded_undated_messages,
    )
}

/// Replace the fixture's chat after changing it and its messages.
async fn rewrite(
    store: &HistoryStore,
    identity: &Identity,
    change: impl FnOnce(&mut crate::shared::protocol::ChatRecord, &mut Vec<MessageRecord>),
) {
    let mut chat = store.chat(identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(identity, "chat").await.unwrap();
    change(&mut chat, &mut messages);
    let mut transaction = store.write(identity).await.unwrap();
    replace_chat(&mut transaction, identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

/// A prompt appended to the chat at `created_at`.
fn appended(messages: &mut Vec<MessageRecord>, id: &str, created_at: i64) {
    messages.push(MessageRecord {
        source: None,
        id: id.into(),
        chat_id: "chat".into(),
        ordinal: i64::try_from(messages.len()).unwrap(),
        role: crate::role::Role::User,
        content: format!("Prompt {id}"),
        projection: format!("Prompt {id}"),
        created_at: Some(created_at),
        context: crate::message_context::MessageContext::Linear,
        attachments: Vec::new(),
        tools: crate::tools::Activity::default(),
        generation: None,
        vector: None,
        origin: mash_model::message_origin::MessageOrigin::Person,
    });
}

/// A publication in flight, here or on the other machine, leaves an
/// unchanged period's row unchanged, though coverage reads partial meanwhile;
/// the machines' heads are put back afterwards.
async fn publishing_leaves_it(store: &HistoryStore, identity: &Identity, initial: &[Scalar]) {
    let heads: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT node_id,head::text FROM mash.machines WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_all(&store.pool)
            .await
            .unwrap();
    for completeness in ["pending", "incomplete", "complete", "pending"] {
        let flipped = sqlx::query("UPDATE mash.machines SET revision=revision+1,head=jsonb_set(coalesce(head,'{}'),'{source_silver}',coalesce(head->'source_silver','{}')||jsonb_build_object('completeness',$2::text)) WHERE group_id=$1")
            .bind(&identity.group_id)
            .bind(completeness)
            .execute(&store.pool)
            .await
            .unwrap();
        assert_eq!(flipped.rows_affected(), 2);
        assert_eq!(
            fingerprint(store, identity).await.0,
            *initial,
            "{completeness}"
        );
    }
    for (node, head) in heads {
        sqlx::query("UPDATE mash.machines SET head=$3::jsonb WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(node)
            .bind(head)
            .execute(&store.pool)
            .await
            .unwrap();
    }
}

#[test]
fn reflection_fingerprint_is_an_ordinary_checked_query() {
    let checked = sql::check(REFLECTION_FINGERPRINT, &[]).unwrap();
    assert!(!checked.uses_tool_calls);
    assert!(checked.sql.contains("hashtextextended"));
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_reflection_fingerprint_changes_with_what_a_period_reads() {
    let (store, identity) = fixture().await;
    let other = Identity {
        node_id: OTHER.into(),
        ..identity.clone()
    };
    store.admit(&other).await.unwrap();
    let (initial, undated) = fingerprint(&store, &identity).await;
    assert_eq!(initial[0], Scalar::Integer(2), "{initial:?}");
    assert_eq!(initial[2], Scalar::Integer(1), "{initial:?}");
    assert_eq!(undated, 1);
    // Unchanged history, even rewritten as it was, gives the same row.
    assert_eq!(fingerprint(&store, &identity).await.0, initial);
    rewrite(&store, &identity, |_, _| {}).await;
    assert_eq!(fingerprint(&store, &identity).await.0, initial);

    // History outside the period leaves it unchanged.
    rewrite(&store, &identity, |_, messages| {
        appended(messages, "later", 9_000);
    })
    .await;
    assert_eq!(fingerprint(&store, &identity).await.0, initial);

    publishing_leaves_it(&store, &identity, &initial).await;

    let mut seen = vec![initial];
    let mut changed = async |store: &HistoryStore, what: &str| {
        let (row, _) = fingerprint(store, &identity).await;
        assert!(
            !seen.contains(&row),
            "{what} left the fingerprint unchanged"
        );
        seen.push(row);
    };
    // A new message in the period.
    rewrite(&store, &identity, |_, messages| {
        appended(messages, "added", 1_500);
    })
    .await;
    changed(&store, "a new message").await;
    // An edit: the same message with other words.
    rewrite(&store, &identity, |_, messages| {
        let added = messages.iter_mut().find(|item| item.id == "added").unwrap();
        added.content = "Other words".into();
        added.projection = "Other words".into();
    })
    .await;
    changed(&store, "an edit").await;
    // An edit of the same length.
    rewrite(&store, &identity, |_, messages| {
        let added = messages.iter_mut().find(|item| item.id == "added").unwrap();
        added.content = "Other world".into();
        added.projection = "Other world".into();
    })
    .await;
    changed(&store, "a same-length edit").await;
    // Who put a message there.
    rewrite(&store, &identity, |_, messages| {
        let added = messages.iter_mut().find(|item| item.id == "added").unwrap();
        added.origin = mash_model::message_origin::MessageOrigin::Program;
    })
    .await;
    changed(&store, "an origin").await;
    // A message's time within the period.
    rewrite(&store, &identity, |_, messages| {
        let added = messages.iter_mut().find(|item| item.id == "added").unwrap();
        added.created_at = Some(1_600);
    })
    .await;
    changed(&store, "a time").await;
    // A rename.
    rewrite(&store, &identity, |chat, _| {
        chat.title = Some("Renamed analysis".into());
    })
    .await;
    changed(&store, "a rename").await;
    // When the chat started and how.
    rewrite(&store, &identity, |chat, _| chat.created_at = Some(900)).await;
    changed(&store, "a start time").await;
    rewrite(&store, &identity, |chat, _| {
        chat.started = mash_model::chat_start::ChatStart::default();
    })
    .await;
    changed(&store, "how the chat started").await;
    // Its repository.
    rewrite(&store, &identity, |chat, _| {
        chat.repository = Some("https://example.com/acme/mash.git".into());
    })
    .await;
    changed(&store, "a repository").await;
    // Forgetting the chat.
    store.forget(&identity, "chat").await.unwrap();
    let (forgotten, _) = fingerprint(&store, &identity).await;
    assert_eq!(forgotten[0], Scalar::Integer(0), "{forgotten:?}");
    assert_eq!(forgotten[2], Scalar::Integer(0), "{forgotten:?}");
    changed(&store, "forgetting").await;
    store.retire(&other).await.unwrap();
    store.retire(&identity).await.unwrap();
}
