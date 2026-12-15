//! A renamed repository is one place: records saved under its old and new
//! addresses, on two machines, are compared once the addresses are one
//! project, and not before.
use super::{OTHER_PORT, PORT, expected, pair};
use crate::history::records::queue_tests::{change, queue, store};
use crate::history::records::records::{Change, DuplicatePolicy, Mutation, Receipt, Scope};
use crate::history::records::tests::{body, citation};
use crate::history::records::{HistoryStore, Identity};
use crate::history::tests::{chat, message};
use crate::projects::{Change as Project, Identifier};
use crate::records::queue::Reason;
use crate::records::review::Action;
use crate::{role::Role, shared::protocol::ChatRecord};

const OLD: &str = "https://github.com/kojah/mash.git";
const NEW: &str = "git@github.com:mashhq/mash.git";

/// A machine with one chat in a checkout of `address`, holding the person's
/// message `said-ID`.
async fn checkout(store: &HistoryStore, group: &str, node: &str, address: &str) -> Identity {
    let identity = Identity {
        group_id: group.into(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let chat = ChatRecord {
        id: node.into(),
        repository: Some(address.into()),
        ..chat()
    };
    let mut said = message(&format!("said-{node}"), 0, Role::User);
    said.chat_id = node.into();
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat, &[said])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    identity
}

async fn save(store: &HistoryStore, identity: &Identity, address: &str, text: &str) -> Receipt {
    let mutation = Mutation {
        operation_id: format!("{}-{text}", identity.node_id),
        change: Change::Create {
            scope: Scope::Repository {
                identity: address.into(),
            },
            body: body(text),
            evidence: vec![citation(&format!("said-{}", identity.node_id))],
            on_duplicate: DuplicatePolicy::Report,
        },
    };
    store.mutate_record(identity, &mutation).await.unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_under_a_renamed_repositorys_two_addresses_may_conflict() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let xenia = checkout(&store, &group, "xenia", OLD).await;
    let laptop = checkout(&store, &group, "laptop", NEW).await;
    let old = save(&store, &xenia, OLD, PORT).await;
    // Two addresses nothing links are two places.
    let new = save(&store, &laptop, NEW, OTHER_PORT).await;
    assert_eq!(new.may_conflict, []);
    assert_eq!(queue(&store, &laptop).await.total, 0);

    // The old address joins the new one's project.
    let join = Project::Join {
        identifier: Identifier::Repository {
            address: OLD.into(),
        },
        project: Identifier::Repository {
            address: NEW.into(),
        },
    };
    store.change_project(&laptop, &join).await.unwrap();
    let found = queue(&store, &laptop).await;
    assert_eq!(found.items[0].reason, Reason::MayConflict);
    assert_eq!(found.items[0].records.len(), 2);
    // A save under the new address is told about the old one's record.
    let revise = Change::Revise {
        scope: None,
        expected: expected(&new),
        body: body(&format!("{OTHER_PORT}.")),
        evidence: vec![citation("said-laptop")],
    };
    let revised = change(&store, &laptop, "revise", revise).await;
    let [suggested] = revised.may_conflict.as_slice() else {
        panic!("{revised:?}");
    };
    assert_eq!(
        (suggested.node_id.as_str(), suggested.id.as_str()),
        ("xenia", old.record_id.as_str())
    );
    // And the person can settle the pair across the two addresses.
    let holds = pair(
        (&laptop, &expected(&revised)),
        (&xenia, &expected(&old)),
        Action::Holds,
        "holds",
    );
    store.review_record(&laptop, &holds).await.unwrap();
    assert_eq!(queue(&store, &laptop).await.total, 0);
}
