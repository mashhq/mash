//! Moving records against a disposable PostgreSQL: a preview names what
//! would move, only a confirm of that preview moves it, and a moved record
//! keeps what it says, who confirmed it and where it came from.
use super::tests::{body, citation};
use super::{HistoryStore, Identity, records};
use crate::history::tests::{chat, message};
use crate::records::moving::Request;
use crate::records::{Body, Change, Details, Kind, Mutation, PreferenceState, Review, Scope};
use crate::{role::Role, shared::protocol::ChatRecord};

const OLD: &str = "/old/notes";

async fn store() -> HistoryStore {
    HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap()
}

/// A machine with one chat in the old folder, where the person said things.
async fn machine(store: &HistoryStore, group: &str, node: &str) -> Identity {
    let identity = Identity {
        group_id: group.into(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let chat = ChatRecord {
        project: Some(OLD.into()),
        ..chat()
    };
    let said = [message("one", 0, Role::User), message("two", 1, Role::User)];
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat, &said)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    identity
}

fn old() -> Scope {
    Scope::LocalProject { path: OLD.into() }
}

fn repository() -> Scope {
    Scope::Repository {
        identity: "https://github.com/sam/notes".into(),
    }
}

fn preference(statement: &str) -> Body {
    Body {
        review: Review::Candidate,
        details: Details::Preference {
            state: PreferenceState::Active,
            conditions: Vec::new(),
        },
        ..body(statement)
    }
}

async fn save(store: &HistoryStore, identity: &Identity, operation: &str, body: Body) -> String {
    let change = Change::Create {
        scope: old(),
        body,
        evidence: vec![citation("one")],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    let mutation = Mutation {
        operation_id: operation.into(),
        change,
    };
    store
        .mutate_record(identity, &mutation)
        .await
        .unwrap()
        .record_id
}

fn from(scope: Scope, to: Scope) -> Request {
    Request {
        ids: Vec::new(),
        from: Some(scope),
        kind: None,
        after: None,
        before: None,
        to,
        confirm: None,
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one move is followed from its preview through a changed selection, the move and the move back"
)]
async fn postgres_records_move_previews_confirms_and_is_undone_by_moving_back() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let xenia = machine(&store, &group, "xenia").await;
    let laptop = machine(&store, &group, "laptop").await;
    let note = save(&store, &xenia, "note", body("Notes are in Markdown")).await;
    let liked = save(&store, &xenia, "liked", preference("Prefers short notes")).await;
    save(&store, &laptop, "theirs", body("The laptop's own note")).await;
    let confirm = Change::Confirm {
        expected: records::Expected {
            id: note.clone(),
            revision: 1,
        },
        evidence: vec![citation("two")],
    };
    let confirmed = Mutation {
        operation_id: "confirm".into(),
        change: confirm,
    };
    store.mutate_record(&xenia, &confirmed).await.unwrap();

    // A preview reads: it names what would move and moves nothing.
    let mut request = from(old(), repository());
    let preview = store.move_records(&xenia, &request).await.unwrap();
    assert!(!preview.moved);
    assert_eq!(
        (preview.decisions, preview.preferences, preview.notes),
        (0, 1, 1)
    );
    let mut ids: Vec<&str> = preview
        .records
        .iter()
        .map(|record| record.id.as_str())
        .collect();
    ids.sort_unstable();
    let mut expected = [liked.as_str(), note.as_str()];
    expected.sort_unstable();
    assert_eq!(ids, expected);
    assert!(preview.records.iter().all(|record| record.scope == old()));
    assert_eq!(
        store.move_records(&xenia, &request).await.unwrap().revision,
        preview.revision
    );
    let get = |id: &str| records::Get {
        id: id.into(),
        history: true,
        ..Default::default()
    };
    assert_eq!(
        store.get_record(&xenia, &get(&note)).await.unwrap().scope,
        old()
    );

    // A filter narrows it, and a different selection is a different preview.
    let mut only = from(old(), repository());
    only.kind = Some(Kind::Preference);
    let narrowed = store.move_records(&xenia, &only).await.unwrap();
    assert_eq!(narrowed.records.len(), 1);
    assert_ne!(narrowed.revision, preview.revision);

    // The selection changes after the preview: its confirm is refused.
    let revise = Change::Revise {
        scope: None,
        expected: records::Expected {
            id: liked.clone(),
            revision: 1,
        },
        body: preference("Prefers short notes with dates"),
        evidence: vec![citation("one")],
    };
    let revised = Mutation {
        operation_id: "revise".into(),
        change: revise,
    };
    store.mutate_record(&xenia, &revised).await.unwrap();
    request.confirm = Some(preview.revision.clone());
    let refused = store.move_records(&xenia, &request).await.unwrap_err();
    assert_eq!(refused.error.kind, crate::ErrorKind::Conflict);
    assert_eq!(
        store.get_record(&xenia, &get(&note)).await.unwrap().scope,
        old()
    );

    // Previewed again and confirmed, both move, in one step.
    request.confirm = None;
    let again = store.move_records(&xenia, &request).await.unwrap();
    request.confirm = Some(again.revision.clone());
    let moved = store.move_records(&xenia, &request).await.unwrap();
    assert!(moved.moved);
    assert_eq!(moved.records.len(), 2);
    let record = store.get_record(&xenia, &get(&note)).await.unwrap();
    assert_eq!(record.scope, repository());
    assert_eq!(record.project.as_ref().unwrap().key, "github.com/sam/notes");
    assert_eq!(record.current_revision, 2);
    let (now, was) = (&record.revisions[0], &record.revisions[1]);
    // The revision says where it came from, and nothing else changed: the
    // statement, its evidence and who confirmed it.
    assert_eq!(now.moved_from, Some(old()));
    assert_eq!(was.moved_from, None);
    assert_eq!(now.body, was.body);
    let cited = |revision: &records::RecordRevision| {
        revision
            .evidence
            .iter()
            .map(|evidence| (evidence.message_id.clone(), evidence.quote.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(cited(now), cited(was));
    assert!(now.evidence_current);
    assert_eq!((now.confirmations, was.confirmations), (1, 1));
    // A candidate stays a candidate.
    let candidate = store.get_record(&xenia, &get(&liked)).await.unwrap();
    assert_eq!(candidate.revisions[0].body.review, Review::Candidate);
    assert_eq!(candidate.scope, repository());
    // Confirming the same preview again finds nothing left where it was.
    let repeat = store.move_records(&xenia, &request).await.unwrap_err();
    assert_eq!(repeat.error.kind, crate::ErrorKind::Conflict);

    // It is found where it now belongs, and by ranked search as before.
    let list = records::List {
        scope: Some(repository()),
        query: Some("markdown".into()),
        ranked: true,
        ..Default::default()
    };
    let page = store.list_records(&xenia, &list).await.unwrap();
    assert_eq!(page.records.len(), 1);
    assert_eq!(page.records[0].id, note);
    let left = records::List {
        scope: Some(old()),
        include_inactive: true,
        ..Default::default()
    };
    assert_eq!(
        store
            .list_records(&xenia, &left)
            .await
            .unwrap()
            .records
            .len(),
        0
    );

    // Moving back undoes it: one more revision, the first scope again.
    let mut back = from(repository(), old());
    back.ids = vec![note.clone()];
    back.from = None;
    let preview = store.move_records(&xenia, &back).await.unwrap();
    assert_eq!(preview.records.len(), 1);
    back.confirm = Some(preview.revision);
    store.move_records(&xenia, &back).await.unwrap();
    let record = store.get_record(&xenia, &get(&note)).await.unwrap();
    assert_eq!((record.scope.clone(), record.current_revision), (old(), 3));
    assert_eq!(record.revisions[0].moved_from, Some(repository()));
    assert_eq!(record.revisions[0].confirmations, 1);

    // A portable backup keeps where each move took a record from.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.ndjson");
    let manifest = store.export_archive(&xenia, &path).await.unwrap();
    let restored = Identity {
        node_id: "restored".into(),
        ..xenia.clone()
    };
    store.admit(&restored).await.unwrap();
    let import = crate::shared::protocol::archive::Import {
        operation_id: "restore".into(),
        digest: manifest.digest,
    };
    store
        .import_archive(&restored, &import, &path)
        .await
        .unwrap();
    let carried: Vec<String> = sqlx::query_scalar("SELECT moved_from FROM mash.record_revisions WHERE group_id=$1 AND node_id='restored' AND moved_from IS NOT NULL")
        .bind(&group).fetch_all(&store.pool).await.unwrap();
    let mut scopes: Vec<String> = carried
        .iter()
        .map(|scope| format!("{:?}", records::decode::<Scope>(scope).unwrap()))
        .collect();
    scopes.sort();
    let mut expected = [old(), old(), repository()].map(|scope| format!("{scope:?}"));
    expected.sort();
    assert_eq!(scopes, expected);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_move_takes_every_machines_records_and_refuses_what_it_must() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let xenia = machine(&store, &group, "xenia").await;
    let laptop = machine(&store, &group, "laptop").await;
    let shared = repository();
    for (identity, operation) in [(&xenia, "ours"), (&laptop, "theirs")] {
        let change = Change::Create {
            scope: Scope::Personal,
            body: body(&format!("A note of {operation}")),
            evidence: vec![citation("one")],
            on_duplicate: records::DuplicatePolicy::Report,
        };
        let mutation = Mutation {
            operation_id: operation.into(),
            change,
        };
        store.mutate_record(identity, &mutation).await.unwrap();
    }
    // The person's notes belong to a project after all: an address is the
    // group's, so the laptop's move from here too.
    let mut request = from(Scope::Personal, shared.clone());
    let preview = store.move_records(&xenia, &request).await.unwrap();
    assert_eq!((preview.records.len(), preview.elsewhere), (2, 0));
    let machines: Vec<&str> = preview
        .records
        .iter()
        .map(|record| record.node_id.as_str())
        .collect();
    assert_eq!(machines, ["laptop", "xenia"]);
    request.confirm = Some(preview.revision);
    assert!(store.move_records(&xenia, &request).await.unwrap().moved);
    let list = |scope: Scope| records::List {
        scope: Some(scope),
        shared: true,
        ..Default::default()
    };
    let moved = store.list_records(&laptop, &list(shared.clone())).await;
    assert_eq!(moved.unwrap().records.len(), 2);
    let kept = store.list_records(&xenia, &list(Scope::Personal)).await;
    assert!(kept.unwrap().records.is_empty());

    // A folder is one machine's: only its records go there, and the
    // others are counted and stay.
    let desk = Scope::LocalProject {
        path: "/desk/notes".into(),
    };
    let mut local = from(shared.clone(), desk.clone());
    let preview = store.move_records(&xenia, &local).await.unwrap();
    assert_eq!((preview.records.len(), preview.elsewhere), (1, 1));
    assert_eq!(preview.records[0].node_id, "xenia");
    local.confirm = Some(preview.revision);
    store.move_records(&xenia, &local).await.unwrap();
    let theirs = store.list_records(&laptop, &list(shared.clone())).await;
    let theirs = theirs.unwrap().records;
    assert_eq!(theirs.len(), 1);
    assert_eq!(theirs[0].node_id.as_deref(), Some("laptop"));

    // Nothing selects everything, and a scope is checked like record text.
    let mut everything = from(Scope::Personal, shared.clone());
    everything.from = None;
    assert!(store.move_records(&xenia, &everything).await.is_err());
    let secret = Scope::Repository {
        identity: "https://ghp_0123456789abcdefghijklmnopqrstuvwxyzAB@github.com/sam/notes".into(),
    };
    assert!(
        store
            .move_records(&xenia, &from(Scope::Personal, secret))
            .await
            .is_err()
    );
    let nowhere = Scope::Repository {
        identity: "not an address".into(),
    };
    assert!(
        store
            .move_records(&xenia, &from(Scope::Personal, nowhere))
            .await
            .is_err()
    );
    // Another machine's record named by its ID moves back to the person.
    let mut back = from(shared, Scope::Personal);
    back.from = None;
    back.ids = theirs.iter().map(|record| record.id.clone()).collect();
    let preview = store.move_records(&xenia, &back).await.unwrap();
    assert_eq!(preview.records.len(), 1);
    back.confirm = Some(preview.revision);
    store.move_records(&xenia, &back).await.unwrap();
    let personal = store.list_records(&laptop, &list(Scope::Personal)).await;
    assert_eq!(personal.unwrap().records.len(), 1);
}
