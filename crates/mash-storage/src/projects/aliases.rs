//! Which project an address or a folder belongs to, from one group's alias
//! rows. A pure lookup: the answer depends on the rows alone, never on the
//! order they were written in.
use super::Key;
use mash_model::project;
use std::collections::BTreeMap;

/// The most aliases followed from one identifier.
const HOPS: usize = 16;

/// One group's aliases: each identifier's project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Aliases {
    rows: BTreeMap<Key, Key>,
}

impl Aliases {
    pub fn new(rows: impl IntoIterator<Item = (Key, Key)>) -> Self {
        Self {
            rows: rows.into_iter().collect(),
        }
    }

    /// The row for exactly this identifier.
    pub fn get(&self, key: &Key) -> Option<&Key> {
        self.rows.get(key)
    }

    /// The project an identifier belongs to: itself, until an alias says
    /// otherwise. An alias may name something that itself has one (a
    /// repository renamed twice), so they are followed to the end. Rows that
    /// lead in a circle, which only a person could have made, all resolve
    /// to the circle's first key in order.
    pub fn project_of(&self, key: &Key) -> Key {
        let mut current = key;
        let mut seen: Vec<&Key> = Vec::new();
        for _ in 0..HOPS {
            if let Some(at) = seen.iter().position(|earlier| *earlier == current) {
                return seen[at..]
                    .iter()
                    .min()
                    .map_or_else(|| current.clone(), |key| (*key).clone());
            }
            match self.rows.get(current) {
                Some(next) if next != current => {
                    seen.push(current);
                    current = next;
                }
                _ => break,
            }
        }
        current.clone()
    }

    /// Every identifier with a row that belongs to `project`, addresses
    /// first. The project's own key is not among them.
    pub fn members(&self, project: &Key) -> Vec<&Key> {
        self.rows
            .keys()
            .filter(|key| *key != project && self.project_of(key) == *project)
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
    use super::super::Kind;
    use super::*;
    use proptest::prelude::*;

    fn repository(value: &str) -> Key {
        Key {
            kind: Kind::Repository,
            node: String::new(),
            value: value.to_owned(),
        }
    }

    fn folder(node: &str, path: &str) -> Key {
        Key {
            kind: Kind::Folder,
            node: node.into(),
            value: path.into(),
        }
    }

    #[test]
    fn an_address_or_folder_is_its_own_project_until_an_alias_says_otherwise() {
        let (kojah, mashium, mashhq) = (
            repository("github.com/kojah/mash"),
            repository("github.com/mashium/mash"),
            repository("github.com/mashhq/mash"),
        );
        let mut rows = vec![(kojah.clone(), mashium.clone())];
        let aliases = Aliases::new(rows.clone());
        assert_eq!(aliases.project_of(&mashhq), mashhq);
        assert_eq!(aliases.project_of(&kojah), mashium);
        let notes = folder("xenia", "/src/notes");
        assert_eq!(aliases.project_of(&notes), notes);
        // Renamed again: the first address follows both steps. A folder
        // joins a project, and a folder that moved joins where it went.
        rows.push((mashium.clone(), mashhq.clone()));
        rows.push((notes.clone(), kojah.clone()));
        let (old, new) = (
            folder("xenia", "/old/scratch"),
            folder("xenia", "/new/scratch"),
        );
        rows.push((old.clone(), new.clone()));
        let aliases = Aliases::new(rows);
        for key in [&kojah, &mashium, &mashhq, &notes] {
            assert_eq!(aliases.project_of(key), mashhq, "{key:?}");
        }
        assert_eq!(aliases.project_of(&old), new);
        assert_eq!(aliases.project_of(&new), new);
        // The same path on another machine is another folder.
        let elsewhere = folder("laptop", "/src/notes");
        assert_eq!(aliases.project_of(&elsewhere), elsewhere);
        assert_eq!(aliases.members(&mashhq), [&kojah, &mashium, &notes]);
        assert_eq!(aliases.members(&new), [&old]);
    }

    #[test]
    fn an_address_detached_from_a_rename_stands_alone() {
        let (a, b) = (repository("github.com/a/x"), repository("github.com/b/x"));
        let aliases = Aliases::new([(a.clone(), a.clone()), (b.clone(), a.clone())]);
        assert_eq!(aliases.project_of(&a), a);
        assert_eq!(aliases.members(&a), [&b]);
    }

    #[test]
    fn rows_that_lead_in_a_circle_resolve_to_one_project() {
        let (start, one, two) = (
            repository("github.com/z/start"),
            repository("github.com/c/one"),
            repository("github.com/b/two"),
        );
        let aliases = Aliases::new([
            (start.clone(), one.clone()),
            (one.clone(), two.clone()),
            (two.clone(), one.clone()),
        ]);
        for key in [&start, &one, &two] {
            assert_eq!(aliases.project_of(key), two, "{key:?}");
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
        let pair = |from: &str, to: &str| (from.to_owned(), to.to_owned());
        // A transfer, then another: the name carried over each time.
        assert_eq!(
            renames(&keys(&[
                "github.com/kojah/mash",
                "github.com/mashium/mash",
                "github.com/mashhq/mash"
            ])),
            [
                pair("github.com/mashium/mash", "github.com/mashhq/mash"),
                pair("github.com/kojah/mash", "github.com/mashhq/mash"),
            ]
        );
        // A rename under one owner, then a transfer: first and last share
        // nothing, and the step between them carries it.
        let twice = keys(&[
            "github.com/kojah/mash",
            "github.com/kojah/reflexx",
            "github.com/org/reflexx",
        ]);
        assert_eq!(renames(&twice).len(), 2);
        // A scratch folder reused for something else joins nothing, and
        // neither does what came before the break.
        assert_eq!(
            renames(&keys(&["github.com/a/foo", "github.com/b/bar"])),
            []
        );
        let broken = keys(&[
            "github.com/a/bar",
            "github.com/a/foo",
            "github.com/b/zed",
            "github.com/b/qux",
        ]);
        assert_eq!(
            renames(&broken),
            [pair("github.com/b/zed", "github.com/b/qux")]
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

    fn rows() -> impl Strategy<Value = BTreeMap<Key, Key>> {
        proptest::collection::btree_map(key(), key(), 0..10)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// Whatever order the rows were inserted in, every identifier
        /// resolves to the same project.
        #[test]
        fn resolution_is_stable_under_alias_insertion_order(
            rows in rows(),
            seed in any::<u64>(),
            asked in key(),
        ) {
            let ordered: Vec<(Key, Key)> = rows.clone().into_iter().collect();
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
        /// its members resolve to it, and what has a row is among them.
        #[test]
        fn a_project_is_where_resolution_ends(rows in rows(), asked in key()) {
            let aliases = Aliases::new(rows.clone());
            let project = aliases.project_of(&asked);
            prop_assert_eq!(aliases.project_of(&project), project.clone());
            for member in aliases.members(&project) {
                prop_assert_eq!(aliases.project_of(member), project.clone());
            }
            if rows.contains_key(&asked) && asked != project {
                prop_assert!(aliases.members(&project).contains(&&asked));
            }
        }

        /// A folder's history joins only earlier addresses to its newest
        /// one, never an address to itself, and each joined address once.
        #[test]
        fn renames_join_distinct_earlier_addresses_to_the_newest(
            history in proptest::collection::vec(
                (0..3u8, 0..3u8).prop_map(|(owner, name)| format!("github.com/o{owner}/n{name}")),
                0..6,
            ),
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
