//! Projects against a disposable PostgreSQL: a renamed repository keeps its
//! memory, groups stay apart, decisions are remembered and undone exactly,
//! and forgetting takes what only the forgotten chat said.
use super::HistoryStore;
use crate::history::records::tests::{body, citation};
use crate::history::tests::{chat, message};
use crate::projects::{Change, Evidence, Identifier, List, Place, Reason, Source};
use crate::records::recall::{Format, Machines, Request};
use crate::records::{self, Mutation, Scope};
use crate::redaction::Policy;
use crate::{role::Role, shared::protocol::ChatRecord, shared::server::Identity};

const CHECKOUT: &str = "/home/james/scratch/mash";
const KOJAH: &str = "https://github.com/kojah/mash.git";
const MASHHQ: &str = "git@github.com:mashhq/mash.git";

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

/// A chat the person wrote one message in, in a folder and under an address.
async fn ran(
    store: &HistoryStore,
    identity: &Identity,
    id: &str,
    folder: Option<&str>,
    repository: Option<&str>,
) {
    let chat = ChatRecord {
        id: id.into(),
        project: folder.map(str::to_owned),
        repository: repository.map(str::to_owned),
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

async fn recalled(store: &HistoryStore, identity: &Identity, scope: Scope) -> Vec<String> {
    let request = Request {
        scope,
        query: None,
        file: None,
        include_personal: false,
        include_review: false,
        limit: None,
        byte_budget: None,
        machines: Machines::Group,
        format: Format::Records,
    };
    let response = store
        .recall_records(identity, &request, Policy::new(false))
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

async fn chat_project(store: &HistoryStore, identity: &Identity, id: &str) -> Option<String> {
    sqlx::query_scalar(
        "SELECT project_id FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(id)
    .fetch_one(&store.pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one history is followed through a rename, a second machine, a worktree and the listing"
)]
async fn postgres_projects_recall_follows_a_renamed_repository_its_worktree_and_other_machines() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let xenia = machine(&store, &group, "xenia").await;
    let laptop = machine(&store, &group, "laptop").await;
    ran(&store, &xenia, "old", Some(CHECKOUT), Some(KOJAH)).await;
    save(
        &store,
        &xenia,
        "old",
        repository(KOJAH),
        "Deploy from the deploy tree",
    )
    .await;
    let path = Scope::LocalProject {
        path: CHECKOUT.into(),
    };
    save(
        &store,
        &xenia,
        "old",
        path,
        "The checkout builds with Cranelift",
    )
    .await;

    // The repository moved: nothing under the new address until it is seen.
    assert_eq!(recalled(&store, &xenia, repository(MASHHQ)).await, [""; 0]);
    ran(&store, &xenia, "new", Some(CHECKOUT), Some(MASHHQ)).await;
    let project = chat_project(&store, &xenia, "new").await;
    assert!(project.is_some());
    assert_eq!(chat_project(&store, &xenia, "old").await, project);
    let both = [
        "Deploy from the deploy tree".to_owned(),
        "The checkout builds with Cranelift".to_owned(),
    ];
    for spelling in [
        MASHHQ,
        "https://github.com/MashHQ/mash",
        "mashhq/mash",
        KOJAH,
    ] {
        assert_eq!(
            recalled(&store, &xenia, repository(spelling)).await,
            both,
            "{spelling}"
        );
    }
    // Another machine gets the project's memory by the address alone, and
    // the record still says where it was saved.
    let request = Request {
        scope: repository("mashhq/mash"),
        query: None,
        file: None,
        include_personal: false,
        include_review: false,
        limit: None,
        byte_budget: None,
        machines: Machines::Group,
        format: Format::Index,
    };
    let index = store
        .recall_records(&laptop, &request, Policy::new(false))
        .await
        .unwrap();
    // The record saved under xenia's path is xenia's: the project has an
    // address, so only what was saved under one travels.
    let lines = index.index.unwrap().lines;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].statement, "Deploy from the deploy tree");
    assert_eq!(
        index.project.as_ref().map(|found| found.name.as_str()),
        Some("mash")
    );
    let list = records::List {
        scope: Some(repository(MASHHQ)),
        shared: true,
        ..Default::default()
    };
    let page = store.list_records(&laptop, &list).await.unwrap();
    assert_eq!(page.records.len(), 2);
    assert!(
        page.records
            .iter()
            .any(|record| record.scope == repository(KOJAH))
    );
    assert!(
        page.records
            .iter()
            .all(|record| record.project == index.project)
    );
    let by_project = records::List {
        project: project.clone(),
        ..Default::default()
    };
    assert_eq!(
        store
            .list_records(&laptop, &by_project)
            .await
            .unwrap()
            .records
            .len(),
        2
    );

    // A worktree is its main checkout, and a third address in it that kept
    // the name joins before any chat ran under it.
    let place = Place {
        folder: "/home/james/scratch/mash-worktrees/topic".into(),
        main_folder: Some(CHECKOUT.into()),
        origin: Some("https://github.com/reflexx/mash".into()),
        remotes: Vec::new(),
    };
    let observed = store
        .observe_place(&xenia, &place, Policy::new(false))
        .await
        .unwrap();
    assert_eq!(observed.project.map(|found| found.id), project);
    assert_eq!(
        observed.also,
        ["github.com/kojah/mash", "github.com/mashhq/mash"]
    );
    assert_eq!(
        recalled(
            &store,
            &xenia,
            repository("https://github.com/reflexx/mash")
        )
        .await,
        both
    );

    let listing = store
        .list_projects(&laptop, &List::default(), Policy::new(false))
        .await
        .unwrap();
    assert_eq!(listing.projects.len(), 1);
    let only = &listing.projects[0];
    assert_eq!((only.chats, only.records), (2, 2));
    let reasons: Vec<(Identifier, Source, Reason)> = only
        .identifiers
        .iter()
        .map(|held| (held.identifier.clone(), held.source, held.reason))
        .collect();
    let address = |address: &str| Identifier::Repository {
        address: address.into(),
    };
    let folder = Identifier::Folder {
        node_id: "xenia".into(),
        path: CHECKOUT.into(),
    };
    assert_eq!(
        reasons,
        [
            (
                address("github.com/kojah/mash"),
                Source::Detected,
                Reason::FirstSeen
            ),
            (
                address("github.com/mashhq/mash"),
                Source::Detected,
                Reason::SameFolder
            ),
            (
                address("github.com/reflexx/mash"),
                Source::Detected,
                Reason::SameFolder
            ),
            (folder, Source::Detected, Reason::SeenWithRepository),
        ]
    );
    assert_eq!(listing.suggestions.len(), 0);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_projects_stay_inside_their_group_and_folders_on_their_machine() {
    let store = store().await;
    let (ours, theirs) = (
        crate::history::token().unwrap(),
        crate::history::token().unwrap(),
    );
    let xenia = machine(&store, &ours, "xenia").await;
    let laptop = machine(&store, &ours, "laptop").await;
    let other = machine(&store, &theirs, "xenia").await;
    ran(&store, &xenia, "one", Some(CHECKOUT), Some(KOJAH)).await;
    ran(&store, &other, "one", Some(CHECKOUT), Some(KOJAH)).await;
    save(&store, &other, "one", repository(KOJAH), "Theirs alone").await;
    assert_eq!(recalled(&store, &xenia, repository(KOJAH)).await, [""; 0]);
    let (mine, others) = (
        chat_project(&store, &xenia, "one").await,
        chat_project(&store, &other, "one").await,
    );
    assert!(mine.is_some() && others.is_some() && mine != others);
    let listing = store
        .list_projects(&xenia, &List::default(), Policy::new(false))
        .await
        .unwrap();
    assert_eq!(listing.projects.len(), 1);
    assert_eq!(listing.projects[0].records, 0);

    // The same path on another machine, or a folder with a telling name, is
    // no evidence: only a folder that was attached has a project.
    ran(&store, &laptop, "there", Some(CHECKOUT), None).await;
    ran(
        &store,
        &xenia,
        "copy",
        Some("/home/james/scratch/mash-copy"),
        None,
    )
    .await;
    ran(&store, &xenia, "here", Some(CHECKOUT), None).await;
    assert_eq!(chat_project(&store, &laptop, "there").await, None);
    assert_eq!(chat_project(&store, &xenia, "copy").await, None);
    assert_eq!(chat_project(&store, &xenia, "here").await, mine);

    // A change names a project of the caller's own group.
    let rename = Change::Rename {
        project: others.unwrap(),
        name: "Stolen".into(),
    };
    assert!(store.change_project(&xenia, &rename).await.is_err());
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one sequence of decisions checks each against the state the one before left"
)]
async fn postgres_projects_decisions_move_memory_are_remembered_and_are_undone_exactly() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let xenia = machine(&store, &group, "xenia").await;
    let laptop = machine(&store, &group, "laptop").await;
    let upstream = "https://github.com/atlas/atlas";
    let fork = "https://github.com/sam/atlas";
    ran(&store, &xenia, "up", Some("/src/atlas"), Some(upstream)).await;
    ran(&store, &laptop, "fork", Some("/src/fork"), Some(fork)).await;
    save(
        &store,
        &xenia,
        "up",
        repository(upstream),
        "Upstream squashes merges",
    )
    .await;
    save(
        &store,
        &laptop,
        "fork",
        repository(fork),
        "The fork carries a patch",
    )
    .await;
    // The same name is no evidence: two projects, and nothing suggested
    // until a checkout shows both addresses.
    let before = store
        .list_projects(&xenia, &List::default(), Policy::new(false))
        .await
        .unwrap();
    assert_eq!((before.projects.len(), before.suggestions.len()), (2, 0));
    let place = Place {
        folder: "/src/fork".into(),
        main_folder: None,
        origin: Some(fork.into()),
        remotes: vec![upstream.into()],
    };
    store
        .observe_place(&laptop, &place, Policy::new(false))
        .await
        .unwrap();
    let asked = store
        .list_projects(&xenia, &List::default(), Policy::new(false))
        .await
        .unwrap();
    assert_eq!(asked.suggestions.len(), 1);
    assert_eq!(asked.suggestions[0].reason, Evidence::OtherRemote);
    let (forked, main) = (
        asked.suggestions[0].project.id.clone(),
        asked.suggestions[0].other_project.id.clone(),
    );
    assert_eq!(
        recalled(&store, &xenia, repository(upstream)).await,
        ["Upstream squashes merges"]
    );

    // Joined from another machine than either was saved on.
    let merge = Change::Merge {
        from: forked.clone(),
        into: main.clone(),
    };
    let merged = store.change_project(&xenia, &merge).await.unwrap();
    assert!(merged.changed);
    assert_eq!(
        chat_project(&store, &laptop, "fork").await.as_deref(),
        Some(main.as_str())
    );
    let both = ["The fork carries a patch", "Upstream squashes merges"];
    assert_eq!(recalled(&store, &xenia, repository(upstream)).await, both);
    assert_eq!(recalled(&store, &laptop, repository(fork)).await, both);
    // The same merge again changes nothing, and the merged ID still resolves.
    let again = store.change_project(&laptop, &merge).await.unwrap();
    assert!(!again.changed);
    assert_eq!(again.revision, merged.revision);
    let by_old = records::List {
        project: Some(forked.clone()),
        shared: true,
        ..Default::default()
    };
    assert_eq!(
        store
            .list_records(&xenia, &by_old)
            .await
            .unwrap()
            .records
            .len(),
        2
    );

    let restore = Change::Restore {
        project: forked.clone(),
    };
    assert!(
        store
            .change_project(&laptop, &restore)
            .await
            .unwrap()
            .changed
    );
    assert_eq!(
        chat_project(&store, &laptop, "fork").await.as_deref(),
        Some(forked.as_str())
    );
    assert_eq!(
        recalled(&store, &laptop, repository(fork)).await,
        ["The fork carries a patch"]
    );
    let after = store
        .list_projects(&xenia, &List::default(), Policy::new(false))
        .await
        .unwrap();
    assert_eq!(after.projects.len(), 2);
    let identifiers = |listing: &crate::projects::Listing, id: &str| {
        let project = listing
            .projects
            .iter()
            .find(|project| project.id == id)
            .unwrap();
        project
            .identifiers
            .iter()
            .map(|held| (held.identifier.clone(), held.source, held.reason))
            .collect::<Vec<_>>()
    };
    assert_eq!(identifiers(&after, &forked), identifiers(&asked, &forked));
    assert_eq!(identifiers(&after, &main), identifiers(&asked, &main));

    // Keep separate is remembered across sightings.
    let keep = Change::KeepSeparate {
        identifier: asked.suggestions[0].identifier.clone(),
        other: asked.suggestions[0].other.clone(),
    };
    store.change_project(&xenia, &keep).await.unwrap();
    store
        .observe_place(&laptop, &place, Policy::new(false))
        .await
        .unwrap();
    let quiet = store
        .list_projects(&xenia, &List::default(), Policy::new(false))
        .await
        .unwrap();
    assert_eq!(quiet.suggestions.len(), 0);

    // A detached folder's chats leave the project and are not attached again.
    let detach = Change::Detach {
        identifier: Identifier::Folder {
            node_id: "xenia".into(),
            path: "/src/atlas/".into(),
        },
    };
    assert!(
        store
            .change_project(&laptop, &detach)
            .await
            .unwrap()
            .changed
    );
    ran(&store, &xenia, "bare", Some("/src/atlas"), None).await;
    assert_eq!(chat_project(&store, &xenia, "bare").await, None);
    ran(&store, &xenia, "later", Some("/src/atlas"), Some(upstream)).await;
    assert_eq!(
        chat_project(&store, &xenia, "later").await.as_deref(),
        Some(main.as_str())
    );
    assert_eq!(chat_project(&store, &xenia, "bare").await, None);
    let actions: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM mash.project_decisions WHERE group_id=$1 ORDER BY sequence",
    )
    .bind(&group)
    .fetch_all(&store.pool)
    .await
    .unwrap();
    assert_eq!(actions, ["merge", "restore", "keep_separate", "detach"]);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_projects_forgetting_a_chat_forgets_what_only_it_said_about_a_project() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let xenia = machine(&store, &group, "xenia").await;
    ran(
        &store,
        &xenia,
        "kept",
        Some("/src/kept"),
        Some("https://github.com/sam/kept"),
    )
    .await;
    ran(
        &store,
        &xenia,
        "secret",
        Some("/src/secret-plan"),
        Some("https://github.com/sam/secret-plan"),
    )
    .await;
    ran(
        &store,
        &xenia,
        "also",
        Some("/src/kept"),
        Some("https://github.com/sam/secret-plan"),
    )
    .await;
    save(
        &store,
        &xenia,
        "secret",
        repository("sam/secret-plan"),
        "Launch in March",
    )
    .await;
    let stored = || async {
        let rows: Vec<String> = sqlx::query_scalar("SELECT value FROM mash.project_identifiers WHERE group_id=$1 UNION ALL SELECT value FROM mash.project_evidence WHERE group_id=$1 UNION ALL SELECT other_value FROM mash.project_evidence WHERE group_id=$1 ORDER BY 1")
            .bind(&group).fetch_all(&store.pool).await.unwrap();
        rows
    };
    assert!(stored().await.contains(&"/src/secret-plan".to_owned()));

    // The folder was named by this chat alone; the address still has a chat.
    store.forget(&xenia, "secret").await.unwrap();
    let left = stored().await;
    assert!(!left.contains(&"/src/secret-plan".to_owned()), "{left:?}");
    assert!(left.contains(&"github.com/sam/secret-plan".to_owned()));
    assert_eq!(
        recalled(&store, &xenia, repository("sam/secret-plan")).await,
        [""; 0]
    );

    store.forget(&xenia, "also").await.unwrap();
    let left = stored().await;
    assert_eq!(left, ["/src/kept", "github.com/sam/kept"]);
    let names: Vec<String> = sqlx::query_scalar("SELECT name FROM mash.projects WHERE group_id=$1")
        .bind(&group)
        .fetch_all(&store.pool)
        .await
        .unwrap();
    assert_eq!(names, ["kept"]);
}
