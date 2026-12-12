//! Which project an address or a folder belongs to, from one group's alias
//! rows. A pure lookup: the answer depends on the rows alone, never on the
//! order they were written in.
use super::{Key, Kind};
use mash_model::project;
use std::collections::BTreeMap;

/// The most aliases followed from one identifier.
const HOPS: usize = 16;

/// One group's aliases: each identifier's project key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Aliases {
    rows: BTreeMap<Key, String>,
}

fn repository(value: &str) -> Key {
    Key {
        kind: Kind::Repository,
        node: String::new(),
        value: value.to_owned(),
    }
}

impl Aliases {
    pub fn new(rows: impl IntoIterator<Item = (Key, String)>) -> Self {
        Self {
            rows: rows.into_iter().collect(),
        }
    }

    /// The row for exactly this identifier.
    pub fn get(&self, key: &Key) -> Option<&str> {
        self.rows.get(key).map(String::as_str)
    }

    /// The project an identifier belongs to. An address without an alias is
    /// its own project; a folder without one has none. An alias may name an
    /// address that itself has one (a repository renamed twice), so they are
    /// followed to the end. Rows that lead in a circle, which only a person
    /// could have made, all resolve to the circle's first key in order.
    pub fn project_of(&self, key: &Key) -> Option<String> {
        let mut current = match key.kind {
            Kind::Repository => key.value.clone(),
            Kind::Folder => self.rows.get(key)?.clone(),
        };
        let mut seen: Vec<String> = Vec::new();
        for _ in 0..HOPS {
            if let Some(at) = seen.iter().position(|earlier| *earlier == current) {
                return seen[at..].iter().min().cloned();
            }
            match self.rows.get(&repository(&current)) {
                Some(next) if *next != current => {
                    seen.push(std::mem::replace(&mut current, next.clone()));
                }
                _ => return Some(current),
            }
        }
        Some(current)
    }

    /// Every identifier with a row that belongs to `project`, addresses
    /// first. The project's own key is not among them.
    pub fn members(&self, project: &str) -> Vec<&Key> {
        self.rows
            .keys()
            .filter(|key| !(key.kind == Kind::Repository && key.value == project))
            .filter(|key| self.project_of(key).as_deref() == Some(project))
            .collect()
    }
}

/// The aliases a folder's history of addresses implies. `history` holds the
/// address keys seen in one folder on one machine, the one seen most
/// recently last. An earlier address joins the newest when each step between
/// them kept the repository's name or its owner: a rename or a transfer.
/// The first step that kept neither ends it, and nothing older is joined.
pub fn renames(history: &[String]) -> Vec<(String, String)> {
    let Some((current, earlier)) = history.split_last() else {
        return Vec::new();
    };
    let mut joined = Vec::new();
    let mut next = current;
    for address in earlier.iter().rev() {
        if address == current || !project::continues(address, next) {
            break;
        }
        if joined.iter().any(|(earlier, _)| earlier == address) {
            continue;
        }
        joined.push((address.clone(), current.clone()));
        next = address;
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn folder(node: &str, path: &str) -> Key {
        Key {
            kind: Kind::Folder,
            node: node.into(),
            value: path.into(),
        }
    }

    #[test]
    fn an_address_is_its_own_project_until_an_alias_says_otherwise() {
        let mut rows = vec![(
            repository("github.com/kojah/mash"),
            "github.com/mashium/mash".to_owned(),
        )];
        let aliases = Aliases::new(rows.clone());
        let of = |aliases: &Aliases, key: &Key| aliases.project_of(key);
        assert_eq!(
            of(&aliases, &repository("github.com/mashhq/mash")).as_deref(),
            Some("github.com/mashhq/mash")
        );
        assert_eq!(
            of(&aliases, &repository("github.com/kojah/mash")).as_deref(),
            Some("github.com/mashium/mash")
        );
        assert_eq!(of(&aliases, &folder("xenia", "/src/mash")), None);
        // Renamed again: the first address follows both steps.
        rows.push((
            repository("github.com/mashium/mash"),
            "github.com/mashhq/mash".to_owned(),
        ));
        rows.push((
            folder("xenia", "/src/notes"),
            "github.com/kojah/mash".to_owned(),
        ));
        let aliases = Aliases::new(rows);
        for key in [
            repository("github.com/kojah/mash"),
            repository("github.com/mashium/mash"),
            repository("github.com/mashhq/mash"),
            folder("xenia", "/src/notes"),
        ] {
            assert_eq!(
                of(&aliases, &key).as_deref(),
                Some("github.com/mashhq/mash"),
                "{key:?}"
            );
        }
        // The same path on another machine is another folder.
        assert_eq!(of(&aliases, &folder("laptop", "/src/notes")), None);
        let members: Vec<&str> = aliases
            .members("github.com/mashhq/mash")
            .into_iter()
            .map(|key| key.value.as_str())
            .collect();
        assert_eq!(
            members,
            [
                "github.com/kojah/mash",
                "github.com/mashium/mash",
                "/src/notes"
            ]
        );
    }

    #[test]
    fn an_address_detached_from_a_rename_stands_alone() {
        let aliases = Aliases::new([
            (repository("github.com/a/x"), "github.com/a/x".to_owned()),
            (repository("github.com/b/x"), "github.com/a/x".to_owned()),
        ]);
        assert_eq!(
            aliases.project_of(&repository("github.com/a/x")).as_deref(),
            Some("github.com/a/x")
        );
        assert_eq!(aliases.members("github.com/a/x").len(), 1);
    }

    #[test]
    fn rows_that_lead_in_a_circle_resolve_to_one_project() {
        let aliases = Aliases::new([
            (
                repository("github.com/z/start"),
                "github.com/c/one".to_owned(),
            ),
            (
                repository("github.com/c/one"),
                "github.com/b/two".to_owned(),
            ),
            (
                repository("github.com/b/two"),
                "github.com/c/one".to_owned(),
            ),
        ]);
        for key in ["github.com/z/start", "github.com/c/one", "github.com/b/two"] {
            assert_eq!(
                aliases.project_of(&repository(key)).as_deref(),
                Some("github.com/b/two"),
                "{key}"
            );
        }
    }

    #[test]
    fn a_folder_s_addresses_join_while_each_step_kept_a_name_or_an_owner() {
        let keys = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        // A transfer, then another: the name carried over each time.
        assert_eq!(
            renames(&keys(&[
                "github.com/kojah/mash",
                "github.com/mashium/mash",
                "github.com/mashhq/mash"
            ])),
            [
                (
                    "github.com/mashium/mash".to_owned(),
                    "github.com/mashhq/mash".to_owned()
                ),
                (
                    "github.com/kojah/mash".to_owned(),
                    "github.com/mashhq/mash".to_owned()
                ),
            ]
        );
        // A rename under one owner, then a transfer: first and last share
        // nothing, and the step between them carries it.
        assert_eq!(
            renames(&keys(&[
                "github.com/kojah/mash",
                "github.com/kojah/reflexx",
                "github.com/org/reflexx"
            ]))
            .len(),
            2
        );
        // A scratch folder reused for something else joins nothing, and
        // neither does what came before the break.
        assert_eq!(
            renames(&keys(&["github.com/a/foo", "github.com/b/bar"])),
            []
        );
        assert_eq!(
            renames(&keys(&[
                "github.com/a/bar",
                "github.com/a/foo",
                "github.com/b/zed",
                "github.com/b/qux"
            ])),
            [("github.com/b/zed".to_owned(), "github.com/b/qux".to_owned())]
        );
        assert_eq!(renames(&keys(&["github.com/a/foo"])), []);
        assert_eq!(renames(&[]), []);
    }

    fn key() -> impl Strategy<Value = Key> {
        prop_oneof![
            (0..6u8).prop_map(|name| repository(&format!("github.com/o/n{name}"))),
            (0..2u8, 0..3u8)
                .prop_map(|(node, path)| folder(&format!("m{node}"), &format!("/f{path}"))),
        ]
    }

    fn rows() -> impl Strategy<Value = BTreeMap<Key, String>> {
        proptest::collection::btree_map(
            key(),
            (0..6u8).prop_map(|name| format!("github.com/o/n{name}")),
            0..10,
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// Whatever order the rows were inserted in, every identifier
        /// resolves to the same project.
        #[test]
        fn resolution_is_stable_under_alias_insertion_order(rows in rows(), seed in any::<u64>(), asked in key()) {
            let ordered: Vec<(Key, String)> = rows.clone().into_iter().collect();
            let mut shuffled = ordered.clone();
            let mut state = seed;
            for index in (1..shuffled.len()).rev() {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                shuffled.swap(index, usize::try_from(state >> 33).unwrap_or(0) % (index + 1));
            }
            let (first, second) = (Aliases::new(ordered), Aliases::new(shuffled));
            prop_assert_eq!(first.project_of(&asked), second.project_of(&asked));
            for key in rows.keys() {
                prop_assert_eq!(first.project_of(key), second.project_of(key));
            }
        }

        /// A project is where resolution ends: its own key resolves to it,
        /// its members resolve to it, and an identifier has one project.
        #[test]
        fn a_project_is_where_resolution_ends(rows in rows(), asked in key()) {
            let aliases = Aliases::new(rows.clone());
            if let Some(project) = aliases.project_of(&asked) {
                prop_assert_eq!(aliases.project_of(&repository(&project)), Some(project.clone()));
                for member in aliases.members(&project) {
                    prop_assert_eq!(aliases.project_of(member), Some(project.clone()));
                }
                if rows.contains_key(&asked) && !(asked.kind == Kind::Repository && asked.value == project) {
                    prop_assert!(aliases.members(&project).contains(&&asked));
                }
            } else {
                prop_assert_eq!(asked.kind, Kind::Folder);
            }
        }

        /// A folder's history joins only addresses to its newest one, never
        /// an address to itself, and each joined address once.
        #[test]
        fn renames_join_distinct_earlier_addresses_to_the_newest(
            history in proptest::collection::vec((0..3u8, 0..3u8).prop_map(|(owner, name)| format!("github.com/o{owner}/n{name}")), 0..6),
        ) {
            let joined = renames(&history);
            let mut seen = std::collections::BTreeSet::new();
            for (from, to) in &joined {
                prop_assert_eq!(Some(to), history.last());
                prop_assert_ne!(from, to);
                prop_assert!(seen.insert(from.clone()));
            }
        }
    }
}
