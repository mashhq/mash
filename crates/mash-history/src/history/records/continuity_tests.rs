//! Durable memory guarantees carried forward from the retired SQLite store.
use super::tests::{body, citation};
use super::{HistoryStore, Identity, records};
use crate::{
    history::tests::{chat, message},
    role::Role,
};
use records::{Body, Change, Expected, Mutation, Receipt, Scope};

mod authorship;
mod capture;
mod origin;
mod pagination;
mod quotes;

async fn fixture() -> (HistoryStore, Identity) {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "continuity".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[
            message("person", 0, Role::User),
            message("agent", 1, Role::Assistant),
            message("later", 2, Role::User),
        ],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    (store, identity)
}

fn create(operation: &str, body: Body) -> Mutation {
    Mutation {
        operation_id: operation.into(),
        change: Change::Create {
            scope: Scope::Personal,
            body,
            evidence: vec![citation("person")],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    }
}

fn expected(receipt: &Receipt) -> Expected {
    Expected {
        id: receipt.record_id.clone(),
        revision: receipt.revision,
    }
}

async fn revise(
    store: &HistoryStore,
    identity: &Identity,
    receipt: &Receipt,
    operation: &str,
) -> Receipt {
    store
        .mutate_record(
            identity,
            &Mutation {
                operation_id: operation.into(),
                change: Change::Revise {
                    scope: None,
                    expected: expected(receipt),
                    body: body(operation),
                    evidence: vec![citation("person")],
                },
            },
        )
        .await
        .unwrap()
}
