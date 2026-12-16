//! Full-text ranking of records: the statement outranks the rationale and the
//! rationale a quote, a masked credential is not matchable, the key follows
//! every write and dies with a forgotten record.
use super::tests::body;
use super::{HistoryStore, Identity, records};
use crate::{
    history::tests::{chat, message},
    role::Role,
    shared::protocol::MessageRecord,
};
use records::recall::{Machines, Request};
use records::{Body, Change, Citation, Expected, Field, List, Mutation, Receipt, Scope};

const SECRET: &str = "API_KEY=\"zq9secretvalue77\"";

/// A machine with one chat; each message's ID is also the start of its text.
async fn machine(texts: &[(&str, &str)]) -> (HistoryStore, Identity) {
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
    let messages: Vec<MessageRecord> = texts
        .iter()
        .zip(0..)
        .map(|((id, text), ordinal)| MessageRecord {
            content: (*text).into(),
            projection: (*text).into(),
            ..message(id, ordinal, Role::User)
        })
        .collect();
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat(), &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    (store, identity)
}

fn cite(message: &str, quote: &str) -> Citation {
    Citation {
        message_id: message.into(),
        session_id: None,
        quote: quote.into(),
        purpose: records::EvidenceUse::Endorsement,
        expected_fingerprint: None,
    }
}

async fn change(store: &HistoryStore, identity: &Identity, name: &str, change: Change) -> Receipt {
    let operation_id = name.into();
    store
        .mutate_record(
            identity,
            &Mutation {
                operation_id,
                change,
            },
        )
        .await
        .unwrap()
}

async fn save(
    store: &HistoryStore,
    identity: &Identity,
    name: &str,
    body: Body,
    evidence: Citation,
) -> Receipt {
    let create = Change::Create {
        scope: Scope::Personal,
        body,
        evidence: vec![evidence],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    change(store, identity, name, create).await
}

fn ranked(query: &str) -> List {
    List {
        query: Some(query.into()),
        ranked: true,
        include_inactive: true,
        ..List::default()
    }
}

/// Each found record's statement and where the query matched, in order.
async fn found(
    store: &HistoryStore,
    identity: &Identity,
    list: &List,
) -> Vec<(String, Vec<Field>)> {
    let page = store.list_records(identity, list).await.unwrap();
    let records = page.records.into_iter();
    records
        .map(|record| {
            let statement = record.revisions[0].body.statement.clone();
            (statement, record.matched)
        })
        .collect()
}

fn recall(query: &str) -> Request {
    Request {
        scope: Scope::Personal,
        query: Some(query.into()),
        file: None,
        include_personal: false,
        include_review: false,
        limit: None,
        byte_budget: None,
        machines: Machines::Group,
        format: records::recall::Format::Records,
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_record_search_ranks_the_statement_over_the_rationale_over_a_quote() {
    let (store, identity) = machine(&[
        ("plain", "we agreed on it"),
        ("quoted", "keep the tessellation cache warm"),
    ])
    .await;
    let plain = cite("plain", "we agreed");
    // Saved first, so newest-first would list the quote match last anyway;
    // the statement match is saved in the middle and must still lead.
    let quote = cite("quoted", "tessellation cache");
    save(&store, &identity, "quote", body("Warm it nightly"), quote).await;
    let statement = body("Tessellation runs on the GPU");
    save(&store, &identity, "statement", statement, plain.clone()).await;
    let rationale = Body {
        rationale: "The tessellation pass is slow".into(),
        ..body("Batch the meshes")
    };
    save(&store, &identity, "rationale", rationale, plain.clone()).await;
    save(&store, &identity, "other", body("Unrelated note"), plain).await;

    let expected = [
        ("Tessellation runs on the GPU", Field::Statement),
        ("Batch the meshes", Field::Rationale),
        ("Warm it nightly", Field::Quote),
    ]
    .map(|(statement, field)| (statement.to_owned(), vec![field]));
    assert_eq!(
        found(&store, &identity, &ranked("tessellation")).await,
        expected
    );
    // Recall ranks the same way and says where each matched.
    let recalled = store
        .recall_records(
            &identity,
            &recall("TESSELLATION!"),
            crate::redaction::Policy::ON,
        )
        .await
        .unwrap();
    let recalled: Vec<_> = recalled
        .records
        .into_iter()
        .map(|item| (item.body.statement, item.matched))
        .collect();
    assert_eq!(recalled, expected);
    assert!(recalled_scores_fall(&store, &identity).await);

    // Every word must be there, in any field; a longer word also matches as
    // a prefix, and a path or identifier by its parts.
    let both = found(&store, &identity, &ranked("slow tessell")).await;
    assert_eq!(both.len(), 1);
    assert_eq!(both[0].1, [Field::Rationale]);
    assert_eq!(
        found(&store, &identity, &ranked("tessellation absent")).await,
        []
    );
    assert_eq!(found(&store, &identity, &ranked("mesh")).await.len(), 1);
    assert_eq!(
        found(&store, &identity, &ranked("meshes_batch"))
            .await
            .len(),
        1
    );
    // Punctuation names no word.
    assert_eq!(found(&store, &identity, &ranked("& | !")).await, []);
    // Unranked, a query stays the phrase in the statement, newest first.
    let phrase = List {
        ranked: false,
        ..ranked("t")
    };
    let statements: Vec<_> = found(&store, &identity, &phrase).await;
    let statements: Vec<_> = statements.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(
        statements,
        [
            "Unrelated note",
            "Batch the meshes",
            "Tessellation runs on the GPU",
            "Warm it nightly"
        ]
    );
}

async fn recalled_scores_fall(store: &HistoryStore, identity: &Identity) -> bool {
    let recalled = store
        .recall_records(
            identity,
            &recall("tessellation"),
            crate::redaction::Policy::ON,
        )
        .await
        .unwrap();
    let scores: Vec<u32> = recalled.records.iter().map(|item| item.score).collect();
    scores.len() == 3 && scores.windows(2).all(|pair| pair[0] > pair[1])
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_record_search_cannot_match_a_masked_credential() {
    let text = format!("deploy with {SECRET} on the bastion");
    let (store, identity) = machine(&[("keyed", &text)]).await;
    save(
        &store,
        &identity,
        "keyed",
        body("Deploy from the bastion"),
        cite("keyed", &text),
    )
    .await;
    // Its value, whole or by prefix; the name beside it stays readable.
    for hidden in ["zq9secretvalue77", "zq9secret"] {
        assert_eq!(
            found(&store, &identity, &ranked(hidden)).await,
            [],
            "{hidden}"
        );
        let request = recall(hidden);
        let recalled =
            store.recall_records(&identity, &request, crate::redaction::Policy::new(false));
        assert!(recalled.await.unwrap().records.is_empty(), "{hidden}");
    }
    // The words around it in the same quote still find the record.
    let around = found(&store, &identity, &ranked("bastion deploy")).await;
    assert_eq!(around.len(), 1);
    assert_eq!(around[0].1, [Field::Statement, Field::Quote]);
    let key: String =
        sqlx::query_scalar("SELECT search_text::text FROM mash.record_revisions WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert!(!key.contains("zq9"), "{key}");
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_record_search_follows_revisions_and_confirmations_and_forgets_with_the_record() {
    let (store, identity) = machine(&[
        ("first", "use the heron build"),
        ("second", "yes, the kestrel runner is right"),
    ])
    .await;
    let saved = save(
        &store,
        &identity,
        "save",
        body("Build with heron"),
        cite("first", "heron build"),
    )
    .await;
    let expected = |revision| Expected {
        id: saved.record_id.clone(),
        revision,
    };
    let revise = Change::Revise {
        scope: None,
        expected: expected(1),
        body: body("Build with osprey"),
        evidence: vec![cite("first", "use the")],
    };
    change(&store, &identity, "revise", revise).await;
    // The current revision's words find it; the replaced ones do not.
    assert_eq!(found(&store, &identity, &ranked("osprey")).await.len(), 1);
    assert_eq!(found(&store, &identity, &ranked("heron")).await, []);
    let confirm = Change::Confirm {
        expected: expected(2),
        evidence: vec![cite("second", "kestrel runner")],
    };
    change(&store, &identity, "confirm", confirm).await;
    let confirmed = found(&store, &identity, &ranked("kestrel")).await;
    assert_eq!(
        confirmed,
        [("Build with osprey".to_owned(), vec![Field::Quote])]
    );
    // Records citing any of the named chats, as `chat` finds one's.
    let citing = |chats: &[&str]| List {
        chats: chats.iter().map(|chat| (*chat).to_owned()).collect(),
        include_inactive: true,
        ..List::default()
    };
    assert_eq!(
        found(&store, &identity, &citing(&["other", "chat"]))
            .await
            .len(),
        1
    );
    assert_eq!(found(&store, &identity, &citing(&["other"])).await, []);
    let many: Vec<String> = (0..51).map(|chat| format!("chat-{chat}")).collect();
    let many = List {
        chats: many,
        ..List::default()
    };
    assert!(store.list_records(&identity, &many).await.is_err());

    // Forgetting removes the key in the transaction that forgets the record.
    change(
        &store,
        &identity,
        "forget",
        Change::Forget {
            expected: expected(2),
        },
    )
    .await;
    assert_eq!(found(&store, &identity, &ranked("osprey")).await, []);
    let request = recall("osprey kestrel");
    let recalled = store.recall_records(&identity, &request, crate::redaction::Policy::ON);
    assert!(recalled.await.unwrap().records.is_empty());
    let keys: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.record_revisions WHERE group_id=$1")
            .bind(&identity.group_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(keys, 0);
}
