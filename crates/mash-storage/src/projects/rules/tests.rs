use super::super::changes::{Change, Moved};
use super::super::{Evidence, Identifier, Key, Kind, Reason, Source};
use super::{Registry, Sighting};
use proptest::prelude::*;
use std::collections::BTreeMap;

const KOJAH: &str = "github.com/kojah/mash";
const MASHIUM: &str = "github.com/mashium/mash";
const MASHHQ: &str = "github.com/mashhq/mash";
const CHECKOUT: &str = "/home/james/scratch/mash";

fn ids() -> impl FnMut() -> String {
    let mut next = 0;
    move || {
        next += 1;
        format!("p{next}")
    }
}

fn chat(node: &str, folder: Option<&str>, address: Option<&str>) -> Sighting {
    Sighting {
        node: node.into(),
        address: address.map(str::to_owned),
        folder: folder.map(str::to_owned),
        ..Sighting::default()
    }
}

fn repository(address: &str) -> Key {
    Key {
        kind: Kind::Repository,
        node: String::new(),
        value: address.into(),
    }
}

fn folder(node: &str, path: &str) -> Key {
    Key {
        kind: Kind::Folder,
        node: node.into(),
        value: path.into(),
    }
}

fn none(_: &str) -> Vec<Moved> {
    Vec::new()
}

#[test]
fn a_transferred_repository_keeps_its_project_through_its_folder() {
    let (mut registry, mut id) = (Registry::default(), ids());
    let first = registry.see(&chat("xenia", Some(CHECKOUT), Some(KOJAH)), &mut id);
    let second = registry.see(&chat("xenia", Some(CHECKOUT), Some(MASHIUM)), &mut id);
    let third = registry.see(&chat("xenia", Some(CHECKOUT), Some(MASHHQ)), &mut id);
    assert_eq!(first.as_deref(), Some("p1"));
    assert_eq!((second, third), (first.clone(), first.clone()));
    assert_eq!(registry.projects.len(), 1);
    assert_eq!(
        registry.identifiers[&repository(MASHHQ)].reason,
        Reason::SameFolder
    );
    assert_eq!(
        registry.identifiers[&folder("xenia", CHECKOUT)].reason,
        Reason::SeenWithRepository
    );
    // A record saved under the first address, and a clone on another
    // machine, resolve by the address alone.
    assert_eq!(
        registry.see(&chat("laptop", None, Some(KOJAH)), &mut id),
        first
    );
    let elsewhere = registry.see(
        &chat("laptop", Some("/Users/j/mash"), Some(MASHHQ)),
        &mut id,
    );
    assert_eq!(elsewhere, first);
    assert_eq!(
        registry.project_of(&folder("laptop", "/Users/j/mash")),
        Some("p1")
    );
    assert_eq!(registry.suggestions().len(), 0);
}

#[test]
fn a_renamed_repository_renames_a_project_the_person_did_not_name() {
    let (mut registry, mut id) = (Registry::default(), ids());
    registry.see(&chat("xenia", Some(CHECKOUT), Some(KOJAH)), &mut id);
    let renamed = "github.com/kojah/reflexx";
    registry.see(&chat("xenia", Some(CHECKOUT), Some(renamed)), &mut id);
    assert_eq!(registry.projects["p1"].name, "reflexx");
    let rename = Change::Rename {
        project: "p1".into(),
        name: "Mash".into(),
    };
    registry.decide(&rename, &mut id, &none).unwrap();
    registry.see(
        &chat("xenia", Some(CHECKOUT), Some("github.com/kojah/again")),
        &mut id,
    );
    assert_eq!(registry.projects["p1"].name, "Mash");
    assert_eq!(registry.projects.len(), 1);
}

#[test]
fn an_unrelated_address_in_the_same_folder_is_a_suggestion_not_a_join() {
    let (mut registry, mut id) = (Registry::default(), ids());
    registry.see(
        &chat("xenia", Some("/tmp/work"), Some("github.com/a/foo")),
        &mut id,
    );
    let other = registry.see(
        &chat("xenia", Some("/tmp/work"), Some("github.com/b/bar")),
        &mut id,
    );
    assert_eq!(other.as_deref(), Some("p2"));
    assert_eq!(
        registry.project_of(&folder("xenia", "/tmp/work")),
        Some("p1")
    );
    let suggestions = registry.suggestions();
    assert_eq!(suggestions.len(), 1);
    assert_eq!(suggestions[0].2, Evidence::PreviousAddress);
    // A chat there with no address stays with the folder's project.
    assert_eq!(
        registry
            .see(&chat("xenia", Some("/tmp/work"), None), &mut id)
            .as_deref(),
        Some("p1")
    );
}

#[test]
fn a_fork_beside_its_upstream_never_joins_by_rule() {
    let (mut registry, mut id) = (Registry::default(), ids());
    let upstream = "github.com/atlas/atlas";
    let fork = "github.com/sam/atlas";
    registry.see(&chat("laptop", Some("/src/atlas"), Some(upstream)), &mut id);
    // The same folder, the same name, but the old address is still a remote.
    let mut forked = chat("laptop", Some("/src/atlas"), Some(fork));
    forked.remotes = vec![upstream.into()];
    forked.observed = true;
    assert_eq!(registry.see(&forked, &mut id).as_deref(), Some("p2"));
    assert_eq!(registry.project_of(&repository(upstream)), Some("p1"));
    let reasons: Vec<Evidence> = registry.evidence.iter().map(|found| found.2).collect();
    assert!(reasons.contains(&Evidence::OtherRemote), "{reasons:?}");
    assert_eq!(registry.suggestions().len(), 1);

    // Keep separate is remembered: nothing is suggested again.
    let keep = Change::KeepSeparate {
        identifier: Identifier::from(&repository(fork)),
        other: Identifier::from(&repository(upstream)),
    };
    registry.decide(&keep, &mut id, &none).unwrap();
    assert_eq!(registry.suggestions().len(), 0);
    registry.see(&forked, &mut id);
    assert_eq!(registry.suggestions().len(), 0);
    let again = Change::AskAgain {
        identifier: Identifier::from(&repository(fork)),
        other: Identifier::from(&repository(upstream)),
    };
    registry.decide(&again, &mut id, &none).unwrap();
    assert_eq!(registry.suggestions().len(), 1);
}

#[test]
fn a_folder_without_an_address_joins_only_by_confirmation() {
    let (mut registry, mut id) = (Registry::default(), ids());
    registry.see(&chat("xenia", Some(CHECKOUT), Some(MASHHQ)), &mut id);
    // Neither a telling name nor a folder below a checkout is evidence.
    for path in [
        "/home/james/scratch/mash-copy",
        "/home/james/scratch/mash/src",
    ] {
        assert_eq!(
            registry.see(&chat("xenia", Some(path), None), &mut id),
            None
        );
    }
    // The same path on another machine is another folder.
    assert_eq!(
        registry.see(&chat("laptop", Some(CHECKOUT), None), &mut id),
        None
    );
    let attach = Change::Attach {
        project: "p1".into(),
        identifier: Identifier::from(&folder("xenia", "/home/james/scratch/mash-copy")),
    };
    registry.decide(&attach, &mut id, &none).unwrap();
    let copy = chat("xenia", Some("/home/james/scratch/mash-copy"), None);
    assert_eq!(registry.see(&copy, &mut id).as_deref(), Some("p1"));
}

#[test]
fn a_detached_address_is_never_attached_there_again_by_rule() {
    let (mut registry, mut id) = (Registry::default(), ids());
    registry.see(&chat("xenia", Some(CHECKOUT), Some(KOJAH)), &mut id);
    registry.see(&chat("xenia", Some(CHECKOUT), Some(MASHHQ)), &mut id);
    let detach = Change::Detach {
        identifier: Identifier::Repository {
            address: "git@github.com:MashHQ/mash.git".into(),
        },
    };
    let outcome = registry.decide(&detach, &mut id, &none).unwrap();
    assert_eq!(outcome.moved[0].project.as_deref(), Some("p1"));
    assert_eq!(outcome.moved[0].reason, Some(Reason::SameFolder));
    assert_eq!(registry.decide(&detach, &mut id, &none).unwrap().moved, []);
    // Seen again in the same folder, it starts its own project.
    let seen = registry.see(&chat("xenia", Some(CHECKOUT), Some(MASHHQ)), &mut id);
    assert_eq!(seen.as_deref(), Some("p2"));
    // The inverse is an attach, which also forgets the "not this project".
    let attach = Change::Attach {
        project: "p1".into(),
        identifier: Identifier::from(&repository(MASHHQ)),
    };
    registry.decide(&attach, &mut id, &none).unwrap();
    assert_eq!(registry.project_of(&repository(MASHHQ)), Some("p1"));
    assert_eq!(registry.exclusions.len(), 0);
}

#[test]
fn a_merge_is_undone_exactly_from_what_it_moved() {
    let (mut registry, mut id) = (Registry::default(), ids());
    registry.see(
        &chat("xenia", Some("/a"), Some("github.com/a/one")),
        &mut id,
    );
    registry.see(
        &chat("xenia", Some("/b"), Some("github.com/b/two")),
        &mut id,
    );
    let before = registry.clone();
    let merge = Change::Merge {
        from: "p2".into(),
        into: "p1".into(),
    };
    let merged = registry.decide(&merge, &mut id, &none).unwrap();
    assert_eq!(merged.moved.len(), 2);
    assert_eq!(registry.project_of(&folder("xenia", "/b")), Some("p1"));
    // An ID that was merged still names the project it went into.
    assert_eq!(registry.resolve("p2").unwrap(), "p1");
    let state = registry.clone();
    assert_eq!(registry.decide(&merge, &mut id, &none).unwrap().moved, []);
    assert_eq!(registry, state);

    let moved = merged.moved.clone();
    let restore = Change::Restore {
        project: "p2".into(),
    };
    registry
        .decide(&restore, &mut id, &move |_| moved.clone())
        .unwrap();
    assert_eq!(registry, before);
}

#[test]
fn a_split_moves_only_identifiers_of_the_project() {
    let (mut registry, mut id) = (Registry::default(), ids());
    registry.see(&chat("xenia", Some(CHECKOUT), Some(KOJAH)), &mut id);
    registry.see(&chat("xenia", Some("/x"), Some("github.com/x/y")), &mut id);
    let stranger = Change::Split {
        project: "p1".into(),
        identifiers: vec![Identifier::from(&repository("github.com/x/y"))],
        name: "Other".into(),
    };
    assert!(registry.decide(&stranger, &mut id, &none).is_err());
    let split = Change::Split {
        project: "p1".into(),
        identifiers: vec![Identifier::from(&folder("xenia", CHECKOUT))],
        name: "Scratch".into(),
    };
    let outcome = registry.decide(&split, &mut id, &none).unwrap();
    let new = outcome.project.unwrap();
    assert_eq!(
        registry.project_of(&folder("xenia", CHECKOUT)),
        Some(new.as_str())
    );
    assert_eq!(
        registry.identifiers[&folder("xenia", CHECKOUT)].source,
        Source::Confirmed
    );
    assert_eq!(registry.project_of(&repository(KOJAH)), Some("p1"));
    assert_eq!(outcome.moved[0].project.as_deref(), Some("p1"));
}

#[derive(Debug, Clone)]
enum Step {
    See(Sighting),
    Attach(usize, Key),
    Detach(Key),
    Merge(usize, usize),
    Keep(Key, Key),
}

fn address() -> impl Strategy<Value = String> {
    (0..3u8, 0..3u8).prop_map(|(owner, name)| format!("github.com/o{owner}/n{name}"))
}

fn key() -> impl Strategy<Value = Key> {
    prop_oneof![
        address().prop_map(|value| repository(&value)),
        (0..2u8, 0..3u8).prop_map(|(node, path)| folder(&format!("m{node}"), &format!("/f{path}"))),
    ]
}

fn sighting() -> impl Strategy<Value = Sighting> {
    (
        0..2u8,
        proptest::option::of(address()),
        proptest::option::of(0..3u8),
        proptest::collection::vec(address(), 0..2),
        any::<bool>(),
    )
        .prop_map(|(node, address, path, remotes, observed)| Sighting {
            node: format!("m{node}"),
            address,
            folder: path.map(|path| format!("/f{path}")),
            remotes,
            observed,
        })
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => sighting().prop_map(Step::See),
        1 => (0..6usize, key()).prop_map(|(project, key)| Step::Attach(project, key)),
        1 => key().prop_map(Step::Detach),
        1 => (0..6usize, 0..6usize).prop_map(|(from, into)| Step::Merge(from, into)),
        1 => (key(), key()).prop_map(|(first, second)| Step::Keep(first, second)),
    ]
}

/// The project an index names, when the registry has that many.
fn nth(registry: &Registry, index: usize) -> Option<String> {
    registry.projects.keys().nth(index).cloned()
}

fn run(registry: &mut Registry, id: &mut dyn FnMut() -> String, step: &Step) {
    let change = match step {
        Step::See(sighting) => {
            registry.see(sighting, id);
            return;
        }
        Step::Attach(project, key) => nth(registry, *project).map(|project| Change::Attach {
            project,
            identifier: Identifier::from(key),
        }),
        Step::Detach(key) => Some(Change::Detach {
            identifier: Identifier::from(key),
        }),
        Step::Merge(from, into) => nth(registry, *from)
            .zip(nth(registry, *into))
            .map(|(from, into)| Change::Merge { from, into }),
        Step::Keep(first, second) => Some(Change::KeepSeparate {
            identifier: Identifier::from(first),
            other: Identifier::from(second),
        }),
    };
    if let Some(change) = change {
        registry.decide(&change, id, &none).unwrap();
    }
}

/// Which identifiers are together, whatever the projects are called.
fn partition(registry: &Registry) -> Vec<Vec<Key>> {
    let mut groups: BTreeMap<&str, Vec<Key>> = BTreeMap::new();
    for (key, held) in &registry.identifiers {
        groups.entry(&held.project).or_default().push(key.clone());
    }
    let mut groups: Vec<Vec<Key>> = groups.into_values().collect();
    groups.sort();
    groups
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Whatever is seen and decided, every identifier belongs to exactly one
    /// live project, every merged project leads to a live one, and nothing
    /// is suggested that an answer or a shared project already settles.
    #[test]
    fn identifiers_always_belong_to_one_live_project(steps in proptest::collection::vec(step(), 0..40)) {
        let (mut registry, mut id) = (Registry::default(), ids());
        for step in &steps {
            run(&mut registry, &mut id, step);
            for held in registry.identifiers.values() {
                let meta = registry.projects.get(&held.project);
                prop_assert!(meta.is_some_and(|meta| meta.merged_into.is_none()));
            }
            for project in registry.projects.keys() {
                let live = registry.resolve(project).unwrap();
                prop_assert!(registry.projects[&live].merged_into.is_none());
            }
            for (first, second, _) in registry.suggestions() {
                let (a, b) = (registry.project_of(first), registry.project_of(second));
                prop_assert!(a.is_some() && b.is_some() && a != b);
                prop_assert!(!registry.excluded(first, b.unwrap()));
            }
        }
    }

    /// A sighting whose project was attached resolves there again, and
    /// seeing it twice changes nothing the second time.
    #[test]
    fn seeing_is_idempotent_and_resolution_is_stable(
        steps in proptest::collection::vec(step(), 0..30),
        seen in sighting(),
    ) {
        let (mut registry, mut id) = (Registry::default(), ids());
        for step in &steps {
            run(&mut registry, &mut id, step);
        }
        let first = registry.see(&seen, &mut id);
        let state = registry.clone();
        prop_assert_eq!(registry.see(&seen, &mut id), first);
        prop_assert_eq!(registry, state);
    }

    /// Merging is idempotent: the same merge again moves nothing.
    #[test]
    fn merging_twice_is_merging_once(
        steps in proptest::collection::vec(step(), 0..30),
        from in 0..6usize,
        into in 0..6usize,
    ) {
        let (mut registry, mut id) = (Registry::default(), ids());
        for step in &steps {
            run(&mut registry, &mut id, step);
        }
        if let Some((from, into)) = nth(&registry, from).zip(nth(&registry, into)) {
            let merge = Change::Merge { from, into };
            registry.decide(&merge, &mut id, &none).unwrap();
            let state = registry.clone();
            prop_assert_eq!(registry.decide(&merge, &mut id, &none).unwrap().moved, vec![]);
            prop_assert_eq!(registry, state);
        }
    }

    /// Attaching distinct identifiers gives the same projects in any order.
    #[test]
    fn attaching_is_stable_under_order(
        steps in proptest::collection::vec(step(), 0..20),
        attached in proptest::collection::btree_map(key(), 0..6usize, 0..6),
        seed in any::<u64>(),
    ) {
        let (mut registry, mut id) = (Registry::default(), ids());
        for step in &steps {
            run(&mut registry, &mut id, step);
        }
        let live: Vec<String> = registry
            .projects
            .iter()
            .filter(|(_, meta)| meta.merged_into.is_none())
            .map(|(project, _)| project.clone())
            .collect();
        prop_assume!(!live.is_empty());
        let changes: Vec<Change> = attached
            .iter()
            .map(|(key, project)| Change::Attach {
                project: live[project % live.len()].clone(),
                identifier: Identifier::from(key),
            })
            .collect();
        let mut shuffled = changes.clone();
        let mut state = seed;
        for index in (1..shuffled.len()).rev() {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            shuffled.swap(index, usize::try_from(state >> 33).unwrap_or(0) % (index + 1));
        }
        let mut other = registry.clone();
        for change in &changes {
            registry.decide(change, &mut id, &none).unwrap();
        }
        for change in &shuffled {
            other.decide(change, &mut id, &none).unwrap();
        }
        prop_assert_eq!(partition(&registry), partition(&other));
        prop_assert_eq!(registry.exclusions, other.exclusions);
    }
}
