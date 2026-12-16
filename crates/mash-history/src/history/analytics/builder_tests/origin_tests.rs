//! Automated messages on the person's side are counted apart from prompts,
//! exposed in the logical views and left out of text selections.
use super::super::{Scalar, Selection, SourceQuery, Text, tests::fixture, tests::query};
use super::postgres_tests::{request, run};
use crate::{history::HistoryStore, shared::server::Identity};
use mash_model::message_origin::MessageOrigin;
use serde_json::json;

/// The fixture's chat with its second, dated user message written by a
/// background task rather than the person.
async fn notified(store: &HistoryStore, identity: &Identity) {
    let chat = store.chat(identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(identity, "chat").await.unwrap();
    messages[1].origin = MessageOrigin::Notification;
    let mut transaction = store.write(identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_automated_messages_are_not_prompts_or_selected_text() {
    let (store, identity) = fixture().await;
    let allowed = [identity.node_id.clone()];
    let counts = request(json!({
        "version":1,"measures":[{"name":"prompts"},{"name":"automated_messages"}]
    }));
    // Before origins are recorded every user message is a prompt.
    let before = run(&store, &identity, &counts).await;
    assert_eq!(before.rows, [[Scalar::Integer(2), Scalar::Integer(0)]]);
    notified(&store, &identity).await;
    let after = run(&store, &identity, &counts).await;
    assert_eq!(after.rows, [[Scalar::Integer(1), Scalar::Integer(1)]]);

    let by_origin = run(
        &store,
        &identity,
        &request(json!({
            "version":1,"grain":"messages","group_by":["origin"],
            "aggregates":[{"op":"count","alias":"messages"}],"order_by":[{"field":"origin"}]
        })),
    )
    .await;
    let expected = [
        [Scalar::Text("notification".into()), Scalar::Integer(1)],
        [Scalar::Text("person".into()), Scalar::Integer(2)],
    ];
    assert_eq!(by_origin.rows, expected);
    let logical = store
        .analyze(
            &identity,
            &allowed,
            &query("SELECT origin,count(*) FROM messages GROUP BY origin ORDER BY origin"),
        )
        .await
        .unwrap();
    assert_eq!(logical.rows, expected);

    let all = store
        .analytics_source(&identity, &allowed, &SourceQuery::default())
        .await
        .unwrap();
    assert_eq!(all.messages.len(), 3);
    assert_eq!(all.messages[1].origin, MessageOrigin::Notification);
    assert_eq!(all.excluded_automated_messages, 0);
    for text in [Text::User, Text::Dialogue] {
        let selected = store
            .analytics_source(
                &identity,
                &allowed,
                &SourceQuery {
                    nodes: None,
                    selection: Some(Selection {
                        text: Some(text),
                        ..Selection::default()
                    }),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            selected
                .messages
                .iter()
                .map(|message| message.id.as_str())
                .collect::<Vec<_>>(),
            ["message-0", "message-2"]
        );
        assert_eq!(selected.excluded_automated_messages, 1);
    }
    store.retire(&identity).await.unwrap();
}
