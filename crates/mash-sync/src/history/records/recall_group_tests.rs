//! Recall across the group's machines: shared scopes reach every machine,
//! machine-bound scopes stay home, and one statement is recalled once.
use super::tests::{body, citation};
use super::{HistoryStore, Identity, records};
use crate::{
    history::tests::{chat, message},
    role::Role,
};
use records::recall::{Machines, Request, Response};
use records::{Body, Change, Details, Mutation, PreferenceState, Receipt, Review, Scope};

mod generated;
mod index;

async fn store() -> HistoryStore {
    HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap()
}

/// A machine in `group` with one chat the person wrote in.
async fn machine(store: &HistoryStore, group: &str, node: &str) -> Identity {
    let identity = Identity {
        group_id: group.into(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(
        &mut transaction,
        &identity,
        &project_chat(),
        &[message("person", 0, Role::User)],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    identity
}

/// A chat in the project's repository and checkout, so records of either
/// scope may cite it.
fn project_chat() -> crate::shared::protocol::ChatRecord {
    crate::shared::protocol::ChatRecord {
        repository: Some("github.com/example/project".into()),
        project: Some("/home/person/project".into()),
        ..chat()
    }
}

fn repository() -> Scope {
    Scope::Repository {
        identity: "github.com/example/project".into(),
    }
}

fn preference(statement: &str, review: Review) -> Body {
    Body {
        review,
        details: Details::Preference {
            state: PreferenceState::Active,
            conditions: Vec::new(),
        },
        ..body(statement)
    }
}

async fn save(
    store: &HistoryStore,
    identity: &Identity,
    operation: &str,
    scope: Scope,
    body: Body,
) -> Result<Receipt, crate::AppError> {
    let change = Change::Create {
        scope,
        body,
        evidence: vec![citation("person")],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    let operation_id = operation.into();
    store
        .mutate_record(
            identity,
            &Mutation {
                operation_id,
                change,
            },
        )
        .await
}

fn request(scope: Scope) -> Request {
    Request {
        scope,
        query: None,
        file: None,
        include_personal: false,
        include_review: false,
        limit: None,
        byte_budget: None,
        machines: Machines::Group,
        format: records::recall::Format::Records,
    }
}

async fn recall(store: &HistoryStore, identity: &Identity, request: &Request) -> Response {
    store
        .recall_records(identity, request, crate::redaction::Policy::ON)
        .await
        .unwrap()
}

fn statements(response: &Response) -> Vec<(String, Option<String>)> {
    let pairs = response.records.iter();
    pairs
        .map(|item| (item.body.statement.clone(), item.node_id.clone()))
        .collect()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_recall_reaches_the_groups_machines_but_not_their_paths() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    let project = Scope::LocalProject {
        path: "/home/person/project".into(),
    };
    save(
        &store,
        &laptop,
        "shared",
        repository(),
        body("Use stock PostgreSQL"),
    )
    .await
    .unwrap();
    save(
        &store,
        &laptop,
        "path",
        project.clone(),
        body("Build in /scratch"),
    )
    .await
    .unwrap();
    save(
        &store,
        &laptop,
        "mine",
        Scope::Personal,
        body("Answer briefly"),
    )
    .await
    .unwrap();
    save(
        &store,
        &desktop,
        "home",
        repository(),
        body("Keep tests bounded"),
    )
    .await
    .unwrap();

    let found = recall(&store, &desktop, &request(repository())).await;
    assert_eq!(found.local_node.as_deref(), Some("desktop"));
    assert_eq!(
        statements(&found),
        [
            ("Keep tests bounded".into(), Some("desktop".into())),
            ("Use stock PostgreSQL".into(), Some("laptop".into())),
        ]
    );
    let shared = &found.records[1];
    assert_eq!(shared.agent, Some(crate::provider::Provider::Codex));
    // Its evidence is the person's message at 1000 ms; it has not ended.
    assert_eq!((shared.valid_from, shared.valid_until), (Some(1000), None));
    // The desktop's own checkout of the project names the same project: its
    // memory, and still not what the laptop saved under its path.
    let by_path = recall(&store, &desktop, &request(project.clone())).await;
    assert_eq!(statements(&by_path), statements(&found));
    // The laptop recalls its own path's record with the project's.
    let at_home = recall(&store, &laptop, &request(repository())).await;
    assert_eq!(
        statements(&at_home),
        [
            ("Use stock PostgreSQL".into(), Some("laptop".into())),
            ("Build in /scratch".into(), Some("laptop".into())),
            ("Keep tests bounded".into(), Some("desktop".into())),
        ]
    );
    // A path no project is known by stays its machine's.
    let stray = Scope::LocalProject {
        path: "/home/person/elsewhere".into(),
    };
    assert_eq!(
        statements(&recall(&store, &desktop, &request(stray)).await),
        []
    );
    let personal = recall(&store, &desktop, &request(Scope::Personal)).await;
    assert_eq!(
        statements(&personal),
        [("Answer briefly".into(), Some("laptop".into()))]
    );

    let mut this = request(repository());
    this.machines = Machines::This;
    let found = recall(&store, &desktop, &this).await;
    assert_eq!(
        statements(&found),
        [("Keep tests bounded".into(), Some("desktop".into()))]
    );
    // An earlier client never names `machines`, so a request without it is
    // group recall, and `this` is all that is sent.
    let encoded = serde_json::to_value(&this).unwrap();
    assert_eq!(encoded["machines"], "this");
    let sent = serde_json::to_value(request(repository())).unwrap();
    assert!(sent.get("machines").is_none());
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_recall_names_every_machine_holding_one_statement() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    let server = machine(&store, &group, "server").await;
    for identity in [&laptop, &desktop] {
        save(
            &store,
            identity,
            "same",
            repository(),
            body("Use stock PostgreSQL"),
        )
        .await
        .unwrap();
    }
    // Only the case differs, so the lowercased statement is the same.
    save(
        &store,
        &server,
        "case",
        repository(),
        body("use STOCK postgresql"),
    )
    .await
    .unwrap();
    // The same words as another kind, or other words, stay separate.
    let other = preference("Use stock PostgreSQL", Review::Established);
    save(&store, &laptop, "kind", repository(), other)
        .await
        .unwrap();
    save(
        &store,
        &laptop,
        "near",
        repository(),
        body("Use stock PostgreSQL 17"),
    )
    .await
    .unwrap();

    let found = recall(&store, &desktop, &request(repository())).await;
    assert_eq!(found.records.len(), 3, "{:?}", statements(&found));
    let first = &found.records[0];
    assert_eq!(first.node_id.as_deref(), Some("desktop"));
    assert_eq!(first.also_on, ["laptop", "server"]);
    assert!(
        found.records[1..]
            .iter()
            .all(|item| item.also_on.is_empty())
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_recall_keeps_its_budgets_across_many_machines() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let mut machines = Vec::new();
    for node in 0..6 {
        let identity = machine(&store, &group, &format!("machine-{node}")).await;
        for index in 0..3 {
            let statement = format!("Machine {node} keeps rule {index}: {}", "x".repeat(20));
            save(
                &store,
                &identity,
                &format!("rule-{index}"),
                repository(),
                body(&statement),
            )
            .await
            .unwrap();
        }
        machines.push(identity);
    }
    let found = recall(&store, &machines[0], &request(repository())).await;
    assert_eq!(found.records.len(), 8);
    assert!(found.truncated);
    assert_eq!(found.scanned, 18);
    // This machine's records come first.
    assert!(
        found.records[..3]
            .iter()
            .all(|item| item.node_id.as_deref() == Some("machine-0"))
    );
    let mut tight = request(repository());
    tight.byte_budget = Some(2048);
    let found = recall(&store, &machines[0], &tight).await;
    assert!(found.truncated && !found.records.is_empty());
    assert!(records::encode(&found).unwrap().len() <= 2048);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_recall_spans_end_where_the_chain_moves_on() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let old = save(
        &store,
        &laptop,
        "old",
        repository(),
        body("Deploy on Fridays"),
    )
    .await
    .unwrap();
    let successor = Body {
        effective_at: Some(5000),
        ..body("Deploy on Mondays")
    };
    let change = Change::Supersede {
        expected: records::Expected {
            id: old.record_id.clone(),
            revision: 1,
        },
        body: successor,
        evidence: vec![citation("person")],
    };
    let operation_id = "supersede".into();
    let new = store
        .mutate_record(
            &laptop,
            &Mutation {
                operation_id,
                change,
            },
        )
        .await
        .unwrap();
    let withdrawn = save(&store, &laptop, "gone", repository(), body("Pin Node 18"))
        .await
        .unwrap();
    let change = Change::Revise {
        expected: records::Expected {
            id: withdrawn.record_id.clone(),
            revision: 1,
        },
        body: Body {
            details: Details::Note {
                state: records::NoteState::Withdrawn,
            },
            ..body("Pin Node 18")
        },
        evidence: vec![citation("person")],
    };
    let operation_id = "withdraw".into();
    store
        .mutate_record(
            &laptop,
            &Mutation {
                operation_id,
                change,
            },
        )
        .await
        .unwrap();
    let get = records::Get {
        id: withdrawn.record_id.clone(),
        ..Default::default()
    };
    let ended_at = store.get_record(&laptop, &get).await.unwrap().revisions[0].recorded_at;

    let mut review = request(repository());
    review.include_review = true;
    let found = recall(&store, &laptop, &review).await;
    let span = |id: &str| {
        let item = found.records.iter().find(|item| item.id == id).unwrap();
        (item.valid_from, item.valid_until)
    };
    assert_eq!(span(&new.record_id), (Some(5000), None));
    assert_eq!(span(&old.record_id), (Some(1000), Some(5000)));
    assert_eq!(span(&withdrawn.record_id), (Some(1000), Some(ended_at)));
    // By default only the successor is recalled.
    let current = recall(&store, &laptop, &request(repository())).await;
    assert_eq!(
        statements(&current),
        [("Deploy on Mondays".into(), Some("laptop".into()))]
    );
}

/// Shrunk from the generated test: a candidate superseded by an established
/// record was still recalled as a candidate.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_recall_leaves_out_a_superseded_candidate() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let guess = preference("Prefer small commits", Review::Candidate);
    let saved = save(&store, &laptop, "guess", repository(), guess)
        .await
        .unwrap();
    let change = Change::Supersede {
        expected: records::Expected {
            id: saved.record_id,
            revision: 1,
        },
        body: preference("Use stock PostgreSQL", Review::Established),
        evidence: vec![citation("person")],
    };
    let operation_id = "settle".into();
    store
        .mutate_record(
            &laptop,
            &Mutation {
                operation_id,
                change,
            },
        )
        .await
        .unwrap();
    let found = recall(&store, &laptop, &request(repository())).await;
    assert_eq!(
        statements(&found),
        [("Use stock PostgreSQL".into(), Some("laptop".into()))]
    );
}
