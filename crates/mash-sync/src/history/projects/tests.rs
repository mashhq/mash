//! Projects against a disposable PostgreSQL: a renamed repository keeps its
//! memory, groups stay apart, what the person links and detaches holds, and
//! forgetting takes a rename only the forgotten chat showed.
use super::HistoryStore;
mod analytics;
mod lookup;
use crate::history::records::tests::{body, citation};
use crate::history::tests::{chat, message};
use crate::projects::{Change, Colour, Identifier, List, Listing, Place, Source};
use crate::records::recall::{Format, Machines, Request};
use crate::records::{self, Mutation, Scope};
use crate::redaction::Policy;
use crate::{role::Role, shared::protocol::ChatRecord, shared::server::Identity};

const CHECKOUT: &str = "/home/james/scratch/mash";
const KOJAH: &str = "https://github.com/kojah/mash.git";
const MASHHQ: &str = "git@github.com:mashhq/mash.git";
const OFF: Policy = Policy::new(false);

async fn store() -> HistoryStore {
    HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap()
}

async fn machine(store: &HistoryStore, group: &str, node: &str) -> Identity {
    let identity = Identity {
        group_id: group.into(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    identity
}

/// A chat the person wrote one message in, in a folder and under an
/// address, last active at `at`.
async fn ran(
    store: &HistoryStore,
    identity: &Identity,
    id: &str,
    at: i64,
    folder: Option<&str>,
    repository: Option<&str>,
) {
    let chat = ChatRecord {
        id: id.into(),
        project: folder.map(str::to_owned),
        repository: repository.map(str::to_owned),
        created_at: Some(at),
        updated_at: Some(at),
        ..chat()
    };
    let mut said = message(&format!("said-{id}"), 0, Role::User);
    said.chat_id = id.into();
    let mut transaction = store.write(identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, identity, &chat, &[said])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

/// An established note under `scope`, citing the chat's message.
async fn save(store: &HistoryStore, identity: &Identity, chat: &str, scope: Scope, text: &str) {
    let change = records::Change::Create {
        scope,
        body: body(text),
        evidence: vec![citation(&format!("said-{chat}"))],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    let mutation = Mutation {
        operation_id: format!("save-{text}"),
        change,
    };
    store.mutate_record(identity, &mutation).await.unwrap();
}

fn repository(address: &str) -> Scope {
    Scope::Repository {
        identity: address.into(),
    }
}

fn address(address: &str) -> Identifier {
    Identifier::Repository {
        address: address.into(),
    }
}

fn request(scope: Scope, format: Format) -> Request {
    Request {
        scope,
        query: None,
        file: None,
        include_personal: false,
        include_review: false,
        limit: None,
        byte_budget: None,
        machines: Machines::Group,
        format,
    }
}

async fn recalled(store: &HistoryStore, identity: &Identity, scope: Scope) -> Vec<String> {
    let response = store
        .recall_records(identity, &request(scope, Format::Records), OFF)
        .await
        .unwrap();
    let mut statements: Vec<String> = response
        .records
        .into_iter()
        .map(|item| item.body.statement)
        .collect();
    statements.sort();
    statements
}

async fn listing(store: &HistoryStore, identity: &Identity) -> Listing {
    store
        .list_projects(identity, &List::default(), OFF)
        .await
        .unwrap()
}

/// Each alias row of the group: what it is, its project and who made it.
async fn rows(store: &HistoryStore, group: &str) -> Vec<(String, String, String)> {
    sqlx::query_as("SELECT value,project_key,source FROM mash.project_aliases WHERE group_id=$1 ORDER BY kind DESC,value")
        .bind(group)
        .fetch_all(&store.pool)
        .await
        .unwrap()
}

fn row(value: &str, project: &str, source: &str) -> (String, String, String) {
    (value.to_owned(), project.to_owned(), source.to_owned())
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one repository is followed through two renames, a second machine, a worktree and what the person then decides"
)]
async fn postgres_projects_recall_follows_a_renamed_repository_its_worktree_and_other_machines() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let xenia = machine(&store, &group, "xenia").await;
    let laptop = machine(&store, &group, "laptop").await;
    ran(&store, &xenia, "old", 1000, Some(CHECKOUT), Some(KOJAH)).await;
    let deploy = "Deploy from the deploy tree";
    save(&store, &xenia, "old", repository(KOJAH), deploy).await;
    let path = Scope::LocalProject {
        path: CHECKOUT.into(),
    };
    let builds = "The checkout builds with Cranelift";
    save(&store, &xenia, "old", path.clone(), builds).await;

    // The repository moved: nothing under the new address until the folder
    // is seen under it. The name carried over, so that is a rename.
    assert_eq!(recalled(&store, &xenia, repository(MASHHQ)).await, [""; 0]);
    ran(&store, &xenia, "new", 2000, Some(CHECKOUT), Some(MASHHQ)).await;
    assert_eq!(
        rows(&store, &group).await,
        [row(
            "github.com/kojah/mash",
            "github.com/mashhq/mash",
            "detected"
        )]
    );
    for spelling in [
        MASHHQ,
        "https://github.com/MashHQ/mash",
        "mashhq/mash",
        KOJAH,
    ] {
        assert_eq!(
            recalled(&store, &xenia, repository(spelling)).await,
            [deploy],
            "{spelling}"
        );
    }
    // Another machine gets it by the address alone, and the record still
    // says where it was saved.
    let index = store
        .recall_records(
            &laptop,
            &request(repository("mashhq/mash"), Format::Index),
            OFF,
        )
        .await
        .unwrap();
    let lines = index.index.unwrap().lines;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].statement, deploy);
    let project = index.project.unwrap();
    assert_eq!(
        (project.key.as_str(), project.name.as_str()),
        ("github.com/mashhq/mash", "mash")
    );
    let list = records::List {
        scope: Some(repository(MASHHQ)),
        shared: true,
        ..Default::default()
    };
    let page = store.list_records(&laptop, &list).await.unwrap();
    assert_eq!(page.records.len(), 1);
    assert_eq!(page.records[0].scope, repository(KOJAH));
    assert_eq!(page.records[0].project.as_ref(), Some(&project));

    // A session in a worktree of the checkout, after the repository moved
    // again: the client reports its main checkout and origin, and the rename
    // is known before any chat under the new address is indexed.
    let place = Place {
        folder: "/home/james/scratch/mash-worktrees/topic".into(),
        main_folder: Some(CHECKOUT.into()),
        origin: Some("https://github.com/reflexx/mash".into()),
    };
    let observed = store.observe_place(&xenia, &place, OFF).await.unwrap();
    assert_eq!(observed.project.unwrap().key, "github.com/reflexx/mash");
    assert_eq!(
        observed.also,
        ["github.com/kojah/mash", "github.com/mashhq/mash"]
    );
    let reflexx = "https://github.com/reflexx/mash";
    assert_eq!(
        recalled(&store, &laptop, repository(reflexx)).await,
        [deploy]
    );

    // The person names the project and links the checkout's folder to it:
    // what was saved under the path is then recalled there, on its machine.
    let describe = Change::Describe {
        project: address(KOJAH),
        name: Some("Mash".into()),
        colour: Some(Colour::Chart2),
        icon: None,
    };
    let described = store.change_project(&laptop, &describe).await.unwrap();
    assert!(described.changed);
    assert!(
        !store
            .change_project(&laptop, &describe)
            .await
            .unwrap()
            .changed
    );
    let folder = Identifier::Folder {
        node_id: "xenia".into(),
        path: format!("{CHECKOUT}/"),
    };
    let join = Change::Join {
        identifier: folder.clone(),
        project: address(MASHHQ),
    };
    assert!(store.change_project(&laptop, &join).await.unwrap().changed);
    assert!(!store.change_project(&xenia, &join).await.unwrap().changed);
    assert_eq!(
        recalled(&store, &xenia, repository(reflexx)).await,
        [deploy, builds]
    );
    assert_eq!(
        recalled(&store, &xenia, path.clone()).await,
        [deploy, builds]
    );
    assert_eq!(
        recalled(&store, &laptop, repository(reflexx)).await,
        [deploy]
    );
    let listed = listing(&store, &laptop).await;
    assert_eq!(listed.projects.len(), 1);
    let only = &listed.projects[0];
    assert_eq!(
        (only.key.as_str(), only.name.as_str()),
        ("github.com/reflexx/mash", "Mash")
    );
    assert_eq!(
        (only.colour, only.records, only.chats),
        (Some(Colour::Chart2), 2, 2)
    );
    let aliases: Vec<(Identifier, Source)> = only
        .aliases
        .iter()
        .map(|alias| (alias.identifier.clone(), alias.source))
        .collect();
    let checkout = Identifier::Folder {
        node_id: "xenia".into(),
        path: CHECKOUT.into(),
    };
    assert_eq!(
        aliases,
        [
            (address("github.com/kojah/mash"), Source::Detected),
            (address("github.com/mashhq/mash"), Source::Detected),
            (checkout, Source::Confirmed),
        ]
    );
    assert_eq!(listed.cases, []);

    // Undo is removing the row. An address Mash had joined then stands
    // alone, and seeing the rename again does not join it back.
    let detach = Change::Detach { identifier: folder };
    assert!(store.change_project(&xenia, &detach).await.unwrap().changed);
    assert_eq!(
        recalled(&store, &xenia, repository(reflexx)).await,
        [deploy]
    );
    let detach = Change::Detach {
        identifier: address(KOJAH),
    };
    assert!(store.change_project(&xenia, &detach).await.unwrap().changed);
    assert_eq!(recalled(&store, &xenia, repository(reflexx)).await, [""; 0]);
    store.detect_renames().await.unwrap();
    ran(&store, &xenia, "again", 3000, Some(CHECKOUT), Some(MASHHQ)).await;
    assert_eq!(recalled(&store, &xenia, repository(reflexx)).await, [""; 0]);
    assert_eq!(recalled(&store, &xenia, repository(KOJAH)).await, [deploy]);
    // Joining it again is the inverse.
    let join = Change::Join {
        identifier: address(KOJAH),
        project: address(reflexx),
    };
    store.change_project(&xenia, &join).await.unwrap();
    assert_eq!(
        recalled(&store, &xenia, repository(reflexx)).await,
        [deploy]
    );
    // What is already part of a project cannot become that project's home.
    let circle = Change::Join {
        identifier: address(reflexx),
        project: address(KOJAH),
    };
    assert!(store.change_project(&xenia, &circle).await.is_err());
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_projects_stay_in_their_group_and_only_a_rename_is_joined_by_itself() {
    let store = store().await;
    let (ours, theirs) = (
        crate::history::token().unwrap(),
        crate::history::token().unwrap(),
    );
    let xenia = machine(&store, &ours, "xenia").await;
    let laptop = machine(&store, &ours, "laptop").await;
    let other = machine(&store, &theirs, "xenia").await;
    ran(&store, &other, "one", 1000, Some(CHECKOUT), Some(KOJAH)).await;
    ran(&store, &other, "two", 2000, Some(CHECKOUT), Some(MASHHQ)).await;
    save(&store, &other, "one", repository(KOJAH), "Theirs alone").await;
    assert_eq!(rows(&store, &theirs).await.len(), 1);

    // Our group saw only the old address: their alias is not ours.
    ran(&store, &xenia, "one", 1000, Some(CHECKOUT), Some(KOJAH)).await;
    save(&store, &xenia, "one", repository(KOJAH), "Ours").await;
    assert_eq!(rows(&store, &ours).await, []);
    assert_eq!(recalled(&store, &xenia, repository(MASHHQ)).await, [""; 0]);
    assert_eq!(
        recalled(&store, &other, repository(MASHHQ)).await,
        ["Theirs alone"]
    );
    assert_eq!(listing(&store, &xenia).await.projects.len(), 1);

    // The same path on another machine is another folder, and a fork in
    // its own folder is its own project: neither is a rename.
    ran(&store, &laptop, "there", 2000, Some(CHECKOUT), Some(MASHHQ)).await;
    ran(
        &store,
        &xenia,
        "fork",
        2000,
        Some("/src/fork"),
        Some("https://github.com/sam/mash"),
    )
    .await;
    assert_eq!(rows(&store, &ours).await, []);
    // A scratch folder reused for an unrelated repository joins nothing,
    // and is named as worth a look with what is saved under the earlier one.
    ran(
        &store,
        &xenia,
        "foo",
        1000,
        Some("/tmp/work"),
        Some("https://github.com/a/foo"),
    )
    .await;
    save(&store, &xenia, "foo", repository("a/foo"), "Foo uses tabs").await;
    ran(
        &store,
        &xenia,
        "bar",
        2000,
        Some("/tmp/work"),
        Some("https://github.com/b/bar"),
    )
    .await;
    assert_eq!(rows(&store, &ours).await, []);
    let cases = listing(&store, &laptop).await.cases;
    assert_eq!(cases.len(), 1);
    assert_eq!(
        (cases[0].node_id.as_str(), cases[0].folder.as_str()),
        ("xenia", "/tmp/work")
    );
    let seen: Vec<(&str, u64)> = cases[0]
        .projects
        .iter()
        .map(|seen| (seen.key.as_str(), seen.records))
        .collect();
    assert_eq!(seen, [("github.com/a/foo", 1), ("github.com/b/bar", 0)]);
    // The person says they are one: the case is settled.
    let join = Change::Join {
        identifier: address("a/foo"),
        project: address("b/bar"),
    };
    store.change_project(&laptop, &join).await.unwrap();
    assert_eq!(listing(&store, &laptop).await.cases, []);
    assert_eq!(
        recalled(&store, &laptop, repository("b/bar")).await,
        ["Foo uses tabs"]
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_projects_a_moved_folder_is_linked_to_where_it_went() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let xenia = machine(&store, &group, "xenia").await;
    ran(&store, &xenia, "notes", 1000, Some("/old/notes"), None).await;
    let old = Scope::LocalProject {
        path: "/old/notes".into(),
    };
    let new = Scope::LocalProject {
        path: "/new/notes".into(),
    };
    save(
        &store,
        &xenia,
        "notes",
        old.clone(),
        "Notes are in Markdown",
    )
    .await;
    assert_eq!(recalled(&store, &xenia, new.clone()).await, [""; 0]);
    // A folder with records is a project by itself, named after the folder.
    let listed = listing(&store, &xenia).await;
    assert_eq!(listed.projects.len(), 1);
    assert_eq!(
        (
            listed.projects[0].key.as_str(),
            listed.projects[0].name.as_str()
        ),
        ("xenia:/old/notes", "notes")
    );
    let folder = |path: &str| Identifier::Folder {
        node_id: "xenia".into(),
        path: path.into(),
    };
    let join = Change::Join {
        identifier: folder("/old/notes"),
        project: folder("/new/notes"),
    };
    let joined = store.change_project(&xenia, &join).await.unwrap();
    assert_eq!(joined.project.unwrap().key, "xenia:/new/notes");
    assert_eq!(
        recalled(&store, &xenia, new).await,
        ["Notes are in Markdown"]
    );
    let listed = listing(&store, &xenia).await;
    assert_eq!(listed.projects[0].key, "xenia:/new/notes");
    assert_eq!(listed.projects[0].records, 1);
    // The record still says where it was saved.
    let list = records::List {
        scope: Some(old),
        ..Default::default()
    };
    let page = store.list_records(&xenia, &list).await.unwrap();
    assert_eq!(
        page.records[0].project.as_ref().unwrap().key,
        "xenia:/new/notes"
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_projects_forgetting_a_chat_forgets_a_rename_only_it_showed() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let xenia = machine(&store, &group, "xenia").await;
    ran(
        &store,
        &xenia,
        "secret",
        1000,
        Some("/src/plan"),
        Some("https://github.com/sam/secret-plan"),
    )
    .await;
    ran(
        &store,
        &xenia,
        "public",
        2000,
        Some("/src/plan"),
        Some("https://github.com/org/secret-plan"),
    )
    .await;
    ran(&store, &xenia, "notes", 1000, Some("/src/notes"), None).await;
    save(
        &store,
        &xenia,
        "secret",
        repository("sam/secret-plan"),
        "Launch in March",
    )
    .await;
    // What the person linked stays through any forgetting.
    let join = Change::Join {
        identifier: Identifier::Folder {
            node_id: "xenia".into(),
            path: "/src/notes".into(),
        },
        project: address("org/secret-plan"),
    };
    store.change_project(&xenia, &join).await.unwrap();
    let rename = row(
        "github.com/sam/secret-plan",
        "github.com/org/secret-plan",
        "detected",
    );
    let linked = row("/src/notes", "github.com/org/secret-plan", "confirmed");
    assert_eq!(rows(&store, &group).await, [rename.clone(), linked.clone()]);
    assert_eq!(
        recalled(&store, &xenia, repository("org/secret-plan")).await,
        ["Launch in March"]
    );

    // The newer chat goes: the earlier address is still named by a chat
    // and a record, so the rename stays.
    store.forget(&xenia, "public").await.unwrap();
    assert_eq!(rows(&store, &group).await, [rename, linked.clone()]);
    // The chat that named the earlier address goes, and its record with it:
    // nothing retained names that address, so its alias goes too.
    store.forget(&xenia, "secret").await.unwrap();
    assert_eq!(rows(&store, &group).await, [linked]);
    assert_eq!(
        recalled(&store, &xenia, repository("org/secret-plan")).await,
        [""; 0]
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_projects_renames_in_stored_chats_are_found_when_the_service_starts() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let xenia = machine(&store, &group, "xenia").await;
    // Two renames, written out of order as a first index writes them.
    ran(
        &store,
        &xenia,
        "third",
        3000,
        Some(CHECKOUT),
        Some("mashhq/mash"),
    )
    .await;
    ran(&store, &xenia, "first", 1000, Some(CHECKOUT), Some(KOJAH)).await;
    ran(
        &store,
        &xenia,
        "second",
        2000,
        Some(CHECKOUT),
        Some("https://github.com/mashium/mash"),
    )
    .await;
    let expected = [
        row(
            "github.com/kojah/mash",
            "github.com/mashhq/mash",
            "detected",
        ),
        row(
            "github.com/mashium/mash",
            "github.com/mashhq/mash",
            "detected",
        ),
    ];
    assert_eq!(rows(&store, &group).await, expected);
    // As for chats stored before projects existed: no rows yet.
    sqlx::query("DELETE FROM mash.project_aliases WHERE group_id=$1")
        .bind(&group)
        .execute(&store.pool)
        .await
        .unwrap();
    store.detect_renames().await.unwrap();
    assert_eq!(rows(&store, &group).await, expected);
    store.detect_renames().await.unwrap();
    assert_eq!(rows(&store, &group).await, expected);
}
