use super::*;
use crate::projects::Kind;
use proptest::prelude::*;

fn repository(value: &str) -> Key {
    Key::repository(value).unwrap()
}

fn folder(node: &str, path: &str) -> Key {
    Key {
        kind: Kind::Folder,
        node: node.into(),
        value: path.into(),
    }
}

fn place(node: &str, project: Option<&str>, main: Option<&str>, repo: Option<&str>) -> Place {
    Place {
        node: node.into(),
        project: project.map(Into::into),
        main_project: main.map(Into::into),
        repository: repo.map(Into::into),
    }
}

/// Atlas was renamed from sam/atlas; a scratch folder on the laptop was
/// joined to it by hand, and the person named it.
fn resolver() -> Resolver {
    let atlas = repository("github.com/atlas/atlas");
    let aliases = Aliases::new([
        (repository("sam/atlas"), atlas.clone()),
        (folder("laptop", "/tmp/scratch"), atlas.clone()),
    ]);
    let named = Reference {
        key: atlas.label(),
        name: "Atlas".into(),
        colour: None,
        icon: None,
    };
    Resolver::new(aliases, HashMap::from([(atlas.label(), named)]))
}

/// The value a filter takes for one chat, with the compiled SQL's rules: a
/// condition on a field the chat did not record is false.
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

#[test]
fn a_chat_belongs_to_its_address_then_its_main_checkout_then_its_folder() {
    let all = of_chat(
        "m",
        Some("/w/topic"),
        Some("/w/main"),
        Some("git@github.com:a/b.git"),
    );
    assert_eq!(all, Some(repository("github.com/a/b")));
    assert_eq!(
        of_chat("m", Some("/w/topic"), Some("/w/main"), None),
        Some(folder("m", "/w/main"))
    );
    assert_eq!(
        of_chat("m", Some("/w/topic/"), None, Some("/srv/git/b")),
        Some(folder("m", "/w/topic"))
    );
    assert_eq!(of_chat("m", None, None, None), None);
}

#[test]
fn chats_are_named_after_their_project_through_the_aliases() {
    let resolver = resolver();
    let mut metadata = ChatMetadata {
        project: Some("/home/sam/atlas".into()),
        repository: Some("https://github.com/sam/atlas.git".into()),
        ..ChatMetadata::default()
    };
    resolver.stamp("desk", &mut metadata);
    assert_eq!(
        metadata.project_key.as_deref(),
        Some("github.com/atlas/atlas")
    );
    assert_eq!(metadata.project_name.as_deref(), Some("Atlas"));
    // A worktree without an origin is its main checkout's.
    let mut worktree = ChatMetadata {
        project: Some("/w/notes-topic".into()),
        main_project: Some("/w/notes".into()),
        ..ChatMetadata::default()
    };
    resolver.stamp("desk", &mut worktree);
    assert_eq!(worktree.project_key.as_deref(), Some("desk:/w/notes"));
    assert_eq!(worktree.project_name.as_deref(), Some("notes"));
    let mut nowhere = ChatMetadata::default();
    resolver.stamp("desk", &mut nowhere);
    assert_eq!((nowhere.project_key, nowhere.project_name), (None, None));
}

#[test]
fn a_filter_names_a_project_by_address_name_or_folder() {
    let resolver = resolver();
    let atlas = resolver.reference(&repository("atlas/atlas"));
    let notes = resolver.reference(&folder("desk", "/w/notes"));
    for value in [
        "sam/atlas",
        "https://github.com/Atlas/Atlas.git",
        "atlas",
        "ATLAS",
        "laptop:/tmp/scratch",
    ] {
        let selector = resolver.selector(&[value.to_owned()]);
        assert!(selector.admits(None, Some(&atlas)), "{value}");
        assert!(!selector.admits(None, Some(&notes)), "{value}");
    }
    let by_folder = resolver.selector(&["/w/notes-topic/".to_owned()]);
    assert!(by_folder.admits(Some("/w/notes-topic"), Some(&notes)));
    assert!(!by_folder.admits(Some("/w/notes"), Some(&notes)));
    assert!(
        !resolver
            .selector(&["nothing".to_owned()])
            .admits(None, Some(&atlas))
    );
}

#[test]
fn a_project_condition_becomes_its_addresses_and_its_machines_folders() {
    let resolver = resolver();
    let places = [
        place(
            "desk",
            Some("/home/sam/atlas"),
            None,
            Some("git@github.com:sam/atlas.git"),
        ),
        place(
            "desk",
            Some("/home/sam/atlas"),
            None,
            Some("https://github.com/atlas/atlas"),
        ),
        place("laptop", Some("/tmp/scratch"), None, None),
        place(
            "laptop",
            Some("/tmp/scratch"),
            None,
            Some("https://github.com/x/other"),
        ),
        place("desk", Some("/tmp/scratch"), None, None),
    ];
    let filter = expand(
        Filter::All(vec![Filter::InProject(vec!["atlas".into()])]),
        &resolver,
        &places,
    )
    .unwrap();
    filter.validate().unwrap();
    let matched: Vec<bool> = places.iter().map(|place| holds(&filter, place)).collect();
    assert_eq!(matched, [true, true, true, false, false]);
    // Nothing known by that name matches nothing.
    let none = expand(Filter::InProject(vec!["zzz".into()]), &resolver, &places).unwrap();
    assert!(places.iter().all(|place| !holds(&none, place)));
}

fn places() -> impl Strategy<Value = Vec<Place>> {
    let one = (
        0..2u8,
        proptest::option::of(0..3u8),
        proptest::option::of(0..2u8),
        proptest::option::of(0..4u8),
    )
        .prop_map(|(node, project, main, repo)| Place {
            node: format!("m{node}"),
            project: project.map(|p| format!("/f{p}")),
            // Indexing reads a main checkout from the chat's own folder.
            main_project: main
                .filter(|_| project.is_some())
                .map(|p| format!("/main{p}")),
            repository: repo.map(|r| match r {
                0 => "https://github.com/sam/atlas.git".to_owned(),
                1 => "git@github.com:atlas/atlas".to_owned(),
                2 => "/srv/git/local".to_owned(),
                _ => "github.com/x/other".to_owned(),
            }),
        });
    proptest::collection::vec(one, 0..12)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// A search filtered by a project finds exactly the chats a chat list
    /// filtered by it shows, for every way a chat records where it ran,
    /// apart from a folder whose chats were indexed both before and after
    /// their main checkout was recorded.
    #[test]
    fn a_resolved_search_filter_selects_the_chats_the_listing_selects(
        places in places(),
        wanted in proptest::sample::select(vec!["atlas", "other", "f0", "main1", "m1:/f2", "local"]),
    ) {
        let consistent = places.iter().all(|a| places.iter().all(|b| {
            a.node != b.node || a.project != b.project || a.main_project == b.main_project
        }));
        prop_assume!(consistent);
        let resolver = resolver();
        let filter = expand(Filter::InProject(vec![wanted.to_owned()]), &resolver, &places).unwrap();
        let selector = resolver.selector(&[wanted.to_owned()]);
        for place in &places {
            let key = of_chat(&place.node, place.project.as_deref(), place.main_project.as_deref(), place.repository.as_deref());
            let reference = key.map(|key| resolver.reference(&key));
            prop_assert_eq!(
                holds(&filter, place),
                selector.admits(place.project.as_deref(), reference.as_ref()),
                "{:?}", place
            );
        }
    }
}
