//! Which recorded checkout a path on the chat's machine lies in.
//!
//! A checkout is known only from what indexing recorded with Git: a chat's
//! folder, the main checkout of a linked worktree or subfolder, and the
//! repository address. Other chats on the same machine add the checkouts
//! they recorded, so an edit in a sibling worktree or another repository
//! finds its repository. A path in no recorded checkout has no repository
//! and is left out; nothing is inferred from folder names.
use super::Chat;
use std::collections::BTreeMap;

/// One chat's recorded place on the machine, as indexing stored it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Place<'a> {
    pub folder: Option<&'a str>,
    pub main_folder: Option<&'a str>,
    pub repository: Option<&'a str>,
    /// When a chat last recorded this place, to order a repository's renames.
    pub latest: i64,
}

/// Claude Code creates agent worktrees inside the checkout they belong to.
const AGENT_WORKTREES: &str = ".claude/worktrees/";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Strength {
    /// Another chat's main checkout recorded without an address.
    Folder,
    /// Another chat's recorded address.
    Other,
    /// This chat's own place.
    Own,
}

enum Slot {
    Held(String, Strength, i64),
    /// Chats disagreeing about one folder's address: neither is trusted
    /// unless a stronger record settles it.
    Conflict(Strength),
}

pub(super) struct Checkouts {
    /// Folder key and the repository key it belongs to.
    roots: Vec<(String, String)>,
}

impl Checkouts {
    pub fn new(chat: &Chat<'_>) -> Self {
        let mut found: BTreeMap<String, Slot> = BTreeMap::new();
        let own = Place {
            folder: chat.folder,
            main_folder: chat.main_folder,
            repository: chat.repository,
            latest: i64::MAX,
        };
        let places = std::iter::once((&own, true)).chain(chat.places.iter().map(|p| (p, false)));
        for (place, own) in places {
            for (folder, repository, strength) in roots(place, own) {
                let slot = found.entry(folder);
                let std::collections::btree_map::Entry::Occupied(mut slot) = slot else {
                    slot.or_insert(Slot::Held(repository, strength, place.latest));
                    continue;
                };
                let next = match slot.get() {
                    Slot::Held(_, held, _) | Slot::Conflict(held) if strength > *held => {
                        Slot::Held(repository, strength, place.latest)
                    }
                    Slot::Held(known, held, latest) if strength == *held => {
                        let renamed = [known.as_str(), repository.as_str()]
                            .iter()
                            .all(|key| crate::project::folder(key).is_none())
                            && crate::project::continues(known, &repository);
                        if *known == repository || renamed {
                            // A renamed repository is the same one: its
                            // latest address names it, as a project does.
                            if (place.latest, &repository) > (*latest, known) {
                                Slot::Held(repository, strength, place.latest)
                            } else {
                                continue;
                            }
                        } else {
                            Slot::Conflict(strength)
                        }
                    }
                    _ => continue,
                };
                slot.insert(next);
            }
        }
        let mut roots: Vec<_> = found
            .into_iter()
            .filter_map(|(folder, slot)| match slot {
                Slot::Held(repository, _, _) => Some((folder, repository)),
                Slot::Conflict(_) => None,
            })
            .collect();
        // A folder inside another of the same repository is a subfolder
        // recorded before its main checkout was, not a checkout of its own;
        // an agent worktree inside one is.
        let snapshot = roots.clone();
        roots.retain(|(folder, repository)| {
            !snapshot.iter().any(|(outer, same)| {
                same == repository
                    && folder
                        .strip_prefix(outer.as_str())
                        .and_then(|rest| rest.strip_prefix('/'))
                        .is_some_and(|rest| !rest.starts_with(AGENT_WORKTREES))
            })
        });
        // An agent worktree recorded without its own address belongs to the
        // checkout it sits in, when that one is known.
        let snapshot = roots.clone();
        for (folder, repository) in &mut roots {
            if let Some(at) = folder.find(&format!("/{AGENT_WORKTREES}"))
                && crate::project::folder(repository).is_some()
                && let Some((parent, _)) = locate_in(&snapshot, &folder[..at])
            {
                parent.clone_into(repository);
            }
        }
        Self { roots }
    }

    /// The repository and repository-relative path of an absolute path.
    pub fn locate(&self, absolute: &str) -> Option<(&str, String)> {
        let (repository, inside) = locate_in(&self.roots, absolute)?;
        Some((repository, super::files::relative(&inside)?))
    }

    /// The repository a working directory belongs to, when it is recorded.
    pub fn repository(&self, directory: &str) -> Option<&str> {
        locate_in(&self.roots, directory).map(|(repository, _)| repository)
    }
}

/// The longest recorded checkout holding a path, and the path inside it.
fn locate_in<'r>(roots: &'r [(String, String)], absolute: &str) -> Option<(&'r str, String)> {
    let absolute = crate::project::folder(absolute).filter(|a| !a.starts_with('~'))?;
    let (folder, repository) = roots
        .iter()
        .filter(|(folder, _)| {
            absolute == *folder
                || (absolute.starts_with(folder.as_str())
                    && (folder.ends_with('/')
                        || absolute.as_bytes().get(folder.len()) == Some(&b'/')))
        })
        .max_by_key(|(folder, _)| folder.len())?;
    let inside = absolute[folder.len()..].trim_start_matches('/');
    // A Claude Code agent worktree shares its checkout's repository and
    // paths; Git's own directory holds no repository files.
    let inside = match inside.strip_prefix(AGENT_WORKTREES) {
        Some(rest) => rest.split_once('/').map_or("", |(_, path)| path),
        None => inside,
    };
    if inside == ".git" || inside.starts_with(".git/") {
        return None;
    }
    Some((repository, inside.to_owned()))
}

/// The checkout folders a place records, with the repository each belongs to.
fn roots(place: &Place<'_>, own: bool) -> Vec<(String, String, Strength)> {
    let Some(folder) = place.folder.and_then(crate::project::folder) else {
        return Vec::new();
    };
    let main = place.main_folder.and_then(crate::project::folder);
    let address = place.repository.and_then(crate::project::address);
    let strength = if own {
        Strength::Own
    } else if address.is_some() {
        Strength::Other
    } else {
        Strength::Folder
    };
    let repository = address
        .clone()
        .or_else(|| main.clone())
        .unwrap_or_else(|| folder.clone());
    let mut roots = Vec::new();
    if let Some(main) = main {
        // A subfolder of the main checkout has its root; a linked worktree's
        // own recorded folder stands for its root, as it always has.
        if !(folder == main || folder.starts_with(&format!("{main}/"))) {
            roots.push((folder, repository.clone(), strength));
        }
        roots.push((main, repository, strength));
    } else if address.is_some() || own {
        // Without a main checkout the folder is the checkout's top, or, for
        // the chat's own folder without Git, the project it is filed under.
        roots.push((folder, repository, strength));
    }
    roots
}
