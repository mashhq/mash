//! When a record held, as `get_record` and `list_records` report it, and the
//! `as_of` and `agent` filters that read it.
use super::tests::{body, citation};
use super::{HistoryStore, Identity, records};
use crate::{
    history::tests::{chat, message},
    provider::Provider,
    role::Role,
};
use records::{Body, Change, Details, Expected, Get, List, Mutation, NoteState, Scope};

/// A machine whose one chat, with Codex, has a message at 1000 and one at 4000.
async fn machine() -> (HistoryStore, Identity) {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "laptop".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    let messages = [
        message("early", 0, Role::User),
        message("late", 3, Role::User),
    ];
    crate::history::replace_chat(&mut transaction, &identity, &chat(), &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    (store, identity)
}

async fn change(store: &HistoryStore, identity: &Identity, name: &str, change: Change) -> String {
    let mutation = Mutation {
        operation_id: name.into(),
        change,
    };
    let receipt = store.mutate_record(identity, &mutation).await.unwrap();
    receipt.record_id
}

async fn create(store: &HistoryStore, identity: &Identity, body: Body, cited: &str) -> String {
    let name = format!("create {}", body.statement);
    let create = Change::Create {
        scope: Scope::Personal,
        body,
        evidence: vec![citation(cited)],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    change(store, identity, &name, create).await
}

async fn supersede(
    store: &HistoryStore,
    identity: &Identity,
    id: &str,
    body: Body,
    cited: &str,
) -> String {
    let name = format!("supersede {id}");
    let supersede = Change::Supersede {
        scope: None,
        expected: Expected {
            id: id.into(),
            revision: 1,
        },
        body,
        evidence: vec![citation(cited)],
    };
    change(store, identity, &name, supersede).await
}

async fn withdraw(store: &HistoryStore, identity: &Identity, id: &str, body: Body) {
    let revise = Change::Revise {
        scope: None,
        expected: Expected {
            id: id.into(),
            revision: 1,
        },
        body: Body {
            details: Details::Note {
                state: NoteState::Withdrawn,
            },
            ..body
        },
        evidence: vec![citation("early")],
    };
    change(store, identity, &format!("withdraw {id}"), revise).await;
}

async fn record(store: &HistoryStore, identity: &Identity, get: Get) -> records::Record {
    store.get_record(identity, &get).await.unwrap()
}

async fn span(store: &HistoryStore, identity: &Identity, id: &str) -> (Option<i64>, Option<i64>) {
    let id = id.into();
    let found = record(
        store,
        identity,
        Get {
            id,
            ..Get::default()
        },
    )
    .await;
    (found.valid_from, found.valid_until)
}

/// The statements a listing returns, in alphabetical order.
async fn listed(store: &HistoryStore, identity: &Identity, request: List) -> Vec<String> {
    let page = store.list_records(identity, &request).await.unwrap();
    let mut statements: Vec<String> = page
        .records
        .into_iter()
        .map(|record| record.revisions[0].body.statement.clone())
        .collect();
    statements.sort();
    statements
}

fn from(at: i64, statement: &str) -> Body {
    Body {
        effective_at: Some(at),
        ..body(statement)
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_record_spans_follow_the_chain() {
    let (store, laptop) = machine().await;
    // Fridays, then Mondays from 5000, then Fridays again with no stated time.
    let first = create(&store, &laptop, body("Deploy on Fridays"), "early").await;
    let second = supersede(
        &store,
        &laptop,
        &first,
        from(5000, "Deploy on Mondays"),
        "early",
    )
    .await;
    let third = supersede(&store, &laptop, &second, body("Deploy on Fridays"), "late").await;
    let id = third.clone();
    let returned = record(
        &store,
        &laptop,
        Get {
            id,
            ..Get::default()
        },
    )
    .await;
    let returned_at = returned.revisions[0].recorded_at;
    // An unknown effective time starts at the earliest cited message.
    assert_eq!(
        span(&store, &laptop, &first).await,
        (Some(1000), Some(5000))
    );
    // A successor without an effective time ends its predecessor when saved.
    assert_eq!(
        span(&store, &laptop, &second).await,
        (Some(5000), Some(returned_at))
    );
    assert_eq!(
        (returned.valid_from, returned.valid_until),
        (Some(4000), None)
    );
    assert_eq!(returned.agent, Some(Provider::Codex));

    let gone = create(&store, &laptop, body("Pin Node 18"), "early").await;
    withdraw(&store, &laptop, &gone, body("Pin Node 18")).await;
    let history = Get {
        id: gone.clone(),
        history: true,
        ..Get::default()
    };
    let withdrawn = record(&store, &laptop, history.clone()).await;
    let ended_at = withdrawn.revisions[0].recorded_at;
    assert_eq!(
        (withdrawn.valid_from, withdrawn.valid_until),
        (Some(1000), Some(ended_at))
    );
    // A page of older history still dates the current revision.
    let older = Get {
        before_revision: Some(2),
        ..history
    };
    let older = record(&store, &laptop, older).await;
    assert_eq!(older.revisions[0].revision, 1);
    assert_eq!(
        (older.valid_from, older.valid_until),
        (Some(1000), Some(ended_at))
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_list_as_of_selects_what_held_then() {
    let (store, laptop) = machine().await;
    let old = create(&store, &laptop, body("Deploy on Fridays"), "early").await;
    supersede(
        &store,
        &laptop,
        &old,
        from(5000, "Deploy on Mondays"),
        "early",
    )
    .await;
    let gone = create(&store, &laptop, from(2000, "Pin Node 18"), "early").await;
    withdraw(&store, &laptop, &gone, from(2000, "Pin Node 18")).await;
    let proposed = Body {
        details: Details::Decision {
            state: records::DecisionState::Proposed,
            decided_by: records::DecidedBy::User,
            alternatives: Vec::new(),
            consequences: Vec::new(),
        },
        ..from(1000, "Move to Rust 2027")
    };
    create(&store, &laptop, proposed, "early").await;
    let at = |as_of: i64| List {
        as_of: Some(as_of),
        ..List::default()
    };
    let none: [&str; 0] = [];

    // Today only the successor is in use.
    let today = listed(&store, &laptop, List::default()).await;
    assert_eq!(today, ["Deploy on Mondays"]);
    // Before anything started, at each start, and on either side of the end.
    assert_eq!(listed(&store, &laptop, at(999)).await, none);
    assert_eq!(
        listed(&store, &laptop, at(1000)).await,
        ["Deploy on Fridays"]
    );
    let both = ["Deploy on Fridays", "Pin Node 18"];
    assert_eq!(listed(&store, &laptop, at(2000)).await, both);
    assert_eq!(listed(&store, &laptop, at(4999)).await, both);
    // The end is exclusive: the successor holds from the moment it starts.
    let after = ["Deploy on Mondays", "Pin Node 18"];
    assert_eq!(listed(&store, &laptop, at(5000)).await, after);
    // The withdrawal was saved now, long after every time above.
    let later = listed(&store, &laptop, at(super::now().unwrap() + 60_000)).await;
    assert_eq!(later, ["Deploy on Mondays"]);
    // What was only proposed never held, but is there for the asking.
    let all = List {
        include_inactive: true,
        ..at(1000)
    };
    let all = listed(&store, &laptop, all).await;
    assert_eq!(all, ["Deploy on Fridays", "Move to Rust 2027"]);

    let by = |agent| List {
        agent: Some(agent),
        ..at(4999)
    };
    assert_eq!(listed(&store, &laptop, by(Provider::Codex)).await, both);
    assert_eq!(
        listed(&store, &laptop, by(Provider::ClaudeCode)).await,
        none
    );
    let refused = store.list_records(&laptop, &at(-1)).await.unwrap_err();
    assert_eq!(refused.error.kind, crate::ErrorKind::Usage);
}

#[test]
fn a_span_holds_from_its_start_up_to_its_end() {
    use super::validity::held;
    assert!(!held(Some(10), Some(20), 9));
    assert!(held(Some(10), Some(20), 10));
    assert!(held(Some(10), Some(20), 19));
    assert!(!held(Some(10), Some(20), 20));
    assert!(held(Some(10), None, i64::MAX));
    // An unknown start never holds, and a span that ends before it starts is empty.
    assert!(!held(None, None, 10));
    assert!(!held(Some(20), Some(10), 15));
}
