//! Chats by project against a disposable PostgreSQL: a renamed repository's
//! chats and a worktree's share their project, a project filter selects them
//! by address, name or folder, and the search filter a project resolves to
//! selects the same chats from what each one recorded.
use super::HistoryStore;
use crate::history::tests::{chat, message};
use crate::projects::chats::{Place, expand};
use crate::projects::{Change, Identifier};
use crate::search_filter::Filter;
use crate::{role::Role, shared::protocol::ChatRecord, shared::server::Identity};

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

/// A chat with one message, in a folder, under an address, and with the
/// main checkout indexing recorded.
async fn ran(
    store: &HistoryStore,
    identity: &Identity,
    id: &str,
    folder: &str,
    main: Option<&str>,
    repository: Option<&str>,
) {
    let record = ChatRecord {
        id: id.into(),
        project: Some(folder.into()),
        repository: repository.map(str::to_owned),
        // The newer chat in a folder names its current address.
        created_at: Some(if id == "old" { 1_000 } else { 2_000 }),
        updated_at: Some(if id == "old" { 1_000 } else { 2_000 }),
        ..chat()
    };
    let mut said = message(&format!("said-{id}"), 0, Role::User);
    said.chat_id = id.into();
    let mut transaction = store.write(identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, identity, &record, &[said])
        .await
        .unwrap();
    sqlx::query("UPDATE mash.chats SET main_project=$4 WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(id)
        .bind(main.map(str::as_bytes))
        .execute(&mut *transaction)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

/// Which chats a filter selects, from the places they recorded.
fn selected(filter: &Filter, places: &[(String, Place)]) -> Vec<String> {
    fn holds(filter: &Filter, place: &Place) -> bool {
        match filter {
            Filter::All(children) => children.iter().all(|child| holds(child, place)),
            Filter::Any(children) => children.iter().any(|child| holds(child, place)),
            Filter::Not(child) => !holds(child, place),
            Filter::Node(values) => values.contains(&place.node),
            Filter::Project(values) => place.project.as_ref().is_some_and(|p| values.contains(p)),
            Filter::Repository(values) => place
                .repository
                .as_ref()
                .is_some_and(|r| values.contains(r)),
            other => panic!("unexpected condition {other:?}"),
        }
    }
    let mut chats: Vec<String> = places
        .iter()
        .filter(|(_, place)| holds(filter, place))
        .map(|(id, _)| id.clone())
        .collect();
    chats.sort();
    chats
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one group's chats are resolved, listed and searched by project"
)]
async fn postgres_chats_resolve_to_their_project_and_filter_by_it() {
    let store = store().await;
    let group = "chat-projects";
    let desk = machine(&store, group, "desk").await;
    let laptop = machine(&store, group, "laptop").await;
    // One checkout seen under the address it had and the one it has now,
    // which the service joins; a worktree of it; and a scratch folder
    // without a repository, with its own worktree.
    ran(
        &store,
        &desk,
        "old",
        "/src/atlas",
        None,
        Some("https://github.com/sam/atlas.git"),
    )
    .await;
    ran(
        &store,
        &desk,
        "new",
        "/src/atlas",
        None,
        Some("git@github.com:atlas/atlas.git"),
    )
    .await;
    ran(
        &store,
        &desk,
        "topic",
        "/w/atlas-topic",
        Some("/src/atlas"),
        Some("https://github.com/atlas/atlas"),
    )
    .await;
    ran(&store, &desk, "notes", "/src/notes", None, None).await;
    ran(
        &store,
        &desk,
        "notes-topic",
        "/w/notes-topic",
        Some("/src/notes"),
        None,
    )
    .await;
    ran(&store, &laptop, "scratch", "/tmp/scratch", None, None).await;
    ran(
        &store,
        &laptop,
        "fork",
        "/tmp/scratch",
        None,
        Some("https://github.com/x/fork"),
    )
    .await;
    store.detect_renames().await.unwrap();
    // The person joins the laptop's scratch folder to Atlas and names it.
    for change in [
        Change::Join {
            identifier: Identifier::Folder {
                node_id: "laptop".into(),
                path: "/tmp/scratch".into(),
            },
            project: Identifier::Repository {
                address: "atlas/atlas".into(),
            },
        },
        Change::Describe {
            project: Identifier::Repository {
                address: "atlas/atlas".into(),
            },
            name: Some("Atlas".into()),
            colour: None,
            icon: None,
        },
    ] {
        store.change_project(&desk, &change).await.unwrap();
    }

    let resolver = store.project_resolver(group).await.unwrap();
    let mut projects = Vec::new();
    for identity in [&desk, &laptop] {
        for mut chat in store.catalog(identity).await.unwrap() {
            resolver.stamp(&chat.node_id, &mut chat.metadata);
            projects.push((
                chat.chat_id,
                chat.metadata.project_key.unwrap(),
                chat.metadata.project_name.unwrap(),
            ));
        }
    }
    projects.sort();
    let row = |id: &str, key: &str, name: &str| (id.to_owned(), key.to_owned(), name.to_owned());
    assert_eq!(
        projects,
        [
            row("fork", "github.com/x/fork", "fork"),
            row("new", "github.com/atlas/atlas", "Atlas"),
            row("notes", "desk:/src/notes", "notes"),
            row("notes-topic", "desk:/src/notes", "notes"),
            row("old", "github.com/atlas/atlas", "Atlas"),
            row("scratch", "github.com/atlas/atlas", "Atlas"),
            row("topic", "github.com/atlas/atlas", "Atlas"),
        ]
    );

    // A search filter resolved from the stored places selects the chats a
    // listing filtered by the same project selects.
    let places = store.chat_places(group).await.unwrap();
    let mut recorded = Vec::new();
    for identity in [&desk, &laptop] {
        for chat in store.catalog(identity).await.unwrap() {
            let place = Place {
                node: chat.node_id.clone(),
                project: chat.metadata.project.clone(),
                main_project: chat.metadata.main_project.clone(),
                repository: chat.metadata.repository.clone(),
            };
            assert!(places.contains(&place), "{place:?}");
            recorded.push((chat.chat_id, place));
        }
    }
    for (wanted, expected) in [
        ("atlas", &["new", "old", "scratch", "topic"][..]),
        ("sam/atlas", &["new", "old", "scratch", "topic"][..]),
        ("desk:/src/notes", &["notes", "notes-topic"][..]),
        ("x/fork", &["fork"][..]),
        ("nothing", &[][..]),
    ] {
        let filter = expand(Filter::InProject(vec![wanted.into()]), &resolver, &places).unwrap();
        filter.validate().unwrap();
        assert_eq!(selected(&filter, &recorded), expected, "{wanted}");
        let selector = resolver.selector(&[wanted.to_owned()]);
        let mut listed: Vec<String> = projects
            .iter()
            .filter(|(id, key, name)| {
                let (_, place) = recorded.iter().find(|(chat, _)| chat == id).unwrap();
                selector.admits(
                    place.project.as_deref(),
                    Some(&crate::projects::Reference {
                        key: key.clone(),
                        name: name.clone(),
                        colour: None,
                        icon: None,
                    }),
                )
            })
            .map(|(id, ..)| id.clone())
            .collect();
        listed.sort();
        assert_eq!(listed, expected, "{wanted}");
    }
    store.pool.close().await;
}
