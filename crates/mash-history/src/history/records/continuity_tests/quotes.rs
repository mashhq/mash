//! Evidence quotes: found across line breaks, refused by item otherwise.
use super::*;
use crate::records::citation::{Problem, Refusal};

const SPOKEN: &str = "We should delegate some\nof the review  to the agents.";

async fn spoken_fixture() -> (HistoryStore, Identity) {
    let (store, identity) = fixture().await;
    let mut person = message("person", 0, Role::User);
    person.content = SPOKEN.into();
    person.projection = SPOKEN.into();
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[person, message("agent", 1, Role::Assistant)],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    (store, identity)
}

fn citing(evidence: Vec<records::Citation>, operation: &str) -> Mutation {
    let mut request = create(operation, body(operation));
    if let Change::Create {
        evidence: cited, ..
    } = &mut request.change
    {
        *cited = evidence;
    }
    request
}

fn quoted(id: &str, quote: &str) -> records::Citation {
    records::Citation {
        quote: quote.into(),
        ..citation(id)
    }
}

fn session(quote: &str) -> records::Citation {
    records::Citation {
        message_id: String::new(),
        session_id: Some("native-session".into()),
        ..quoted("", quote)
    }
}

async fn refusal(store: &HistoryStore, identity: &Identity, request: &Mutation) -> Refusal {
    let error = store.mutate_record(identity, request).await.unwrap_err();
    Refusal::read(&error).unwrap_or_else(|| panic!("{}", error.error.message))
}

async fn stored_quote(store: &HistoryStore, identity: &Identity, receipt: Receipt) -> String {
    let record = store
        .get_record(
            identity,
            &records::Get {
                id: receipt.record_id,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    record.revisions[0].evidence[0].quote.clone()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_quotes_match_across_line_breaks_and_refusals_name_their_item() {
    let (store, identity) = spoken_fixture().await;
    let broken = "delegate some of the review to the agents";
    let saved = store
        .mutate_record(&identity, &citing(vec![quoted("person", broken)], "broken"))
        .await
        .unwrap();
    // The message's own words are kept, so the quote stays verbatim in it.
    assert_eq!(
        stored_quote(&store, &identity, saved).await,
        "delegate some\nof the review  to the agents"
    );
    let typo = citing(
        vec![
            quoted("person", "delegate some"),
            quoted("person", "deleagte some of the review"),
        ],
        "typo",
    );
    let refused = refusal(&store, &identity, &typo).await;
    assert_eq!(refused, Refusal::new(1, Problem::QuoteNotInMessage));
    assert_eq!(refused.error().error.kind, crate::ErrorKind::Usage);
    let changed = records::Citation {
        expected_fingerprint: Some("stale".into()),
        ..quoted("person", "delegate some")
    };
    assert_eq!(
        refusal(&store, &identity, &citing(vec![changed], "changed")).await,
        Refusal::new(0, Problem::MessageChanged)
    );
    assert_eq!(
        refusal(
            &store,
            &identity,
            &citing(vec![quoted("gone", "x")], "gone")
        )
        .await,
        Refusal::new(0, Problem::MessageMissing)
    );

    // A session that is not in history yet is refused without committing,
    // so the same operation saves once it is.
    let live = citing(vec![session(broken)], "live");
    assert_eq!(
        refusal(&store, &identity, &live).await,
        Refusal::new(0, Problem::SessionNotIndexed)
    );
    let mut transaction = store.write(&identity).await.unwrap();
    sqlx::query(
        "UPDATE mash.chats SET source_session='native-session' WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&mut *transaction)
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    let saved = store.mutate_record(&identity, &live).await.unwrap();
    assert_eq!(
        stored_quote(&store, &identity, saved).await,
        "delegate some\nof the review  to the agents"
    );
    assert_eq!(
        refusal(
            &store,
            &identity,
            &citing(vec![session("delegate all of the review")], "absent")
        )
        .await,
        Refusal::new(0, Problem::QuoteNotInSession)
    );
    store.retire(&identity).await.unwrap();
}
