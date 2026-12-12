//! The rules that decide which project a chat, a record or a checkout
//! belongs to, and the person's decisions, over one group's identifiers held
//! in memory. The service loads a [`Registry`], lets it see or decide, and
//! stores what changed; nothing here touches a database.
//!
//! An identifier is attached automatically only on strong evidence: a known
//! address, or a new address in a folder of a project that kept the
//! repository's name or owner while the old address is not still a remote of
//! the checkout. Forks never join by rule, and a name alone is never evidence.
use super::changes::Moved;
use super::{Colour, Evidence, Identifier, Key, Kind, Reason, Source};
use crate::AppError;
use mash_model::project;
use std::collections::{BTreeMap, BTreeSet};

mod decisions;
pub use decisions::Outcome;
#[cfg(test)]
mod tests;

/// Where something was seen: a chat's facts, a record's scope or a client's
/// checkout. Addresses and folders are already keys.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Sighting {
    pub node: String,
    pub address: Option<String>,
    pub folder: Option<String>,
    /// The checkout's other remotes.
    pub remotes: Vec<String>,
    /// A client reported its checkout, rather than a chat having run there.
    pub observed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub project: String,
    pub source: Source,
    pub reason: Reason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    pub name: String,
    /// The person named it; a detected name follows its newest address.
    pub named: bool,
    pub colour: Option<Colour>,
    pub icon: Option<String>,
    pub styled: bool,
    pub merged_into: Option<String>,
}

/// Everything the rules read and write for one group.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registry {
    pub projects: BTreeMap<String, Meta>,
    pub identifiers: BTreeMap<Key, Held>,
    /// "This identifier is not this project."
    pub exclusions: BTreeSet<(Key, String)>,
    pub evidence: BTreeSet<(Key, Key, Evidence)>,
}

impl Registry {
    pub fn project_of(&self, key: &Key) -> Option<&str> {
        self.identifiers.get(key).map(|held| held.project.as_str())
    }

    /// The project a sighting belongs to as things are, attaching nothing:
    /// its address's, else its folder's.
    pub fn lookup(&self, sighting: &Sighting) -> Option<&str> {
        let key = |kind, node: &str, value: &String| Key {
            kind,
            node: node.to_owned(),
            value: value.clone(),
        };
        let address = sighting.address.as_ref();
        let folder = sighting.folder.as_ref();
        address
            .and_then(|value| self.project_of(&key(Kind::Repository, "", value)))
            .or_else(|| {
                folder.and_then(|value| self.project_of(&key(Kind::Folder, &sighting.node, value)))
            })
    }

    /// The repository addresses of a project.
    pub fn addresses<'a>(&'a self, project: &'a str) -> impl Iterator<Item = &'a str> {
        self.identifiers
            .iter()
            .filter(move |(key, held)| key.kind == Kind::Repository && held.project == project)
            .map(|(key, _)| key.value.as_str())
    }

    pub fn excluded(&self, key: &Key, project: &str) -> bool {
        self.exclusions.contains(&(key.clone(), project.to_owned()))
    }

    /// The live project an ID names, following merges.
    pub fn resolve(&self, id: &str) -> Result<String, AppError> {
        let mut current = id;
        for _ in 0..16 {
            match self.projects.get(current) {
                Some(Meta {
                    merged_into: Some(next),
                    ..
                }) => current = next,
                Some(_) => return Ok(current.to_owned()),
                None => break,
            }
        }
        Err(AppError::usage(format!("no project {id}")))
    }

    fn create(&mut self, name: &str, id: &mut dyn FnMut() -> String) -> String {
        let project = id();
        self.projects.insert(
            project.clone(),
            Meta {
                name: name.to_owned(),
                named: false,
                colour: None,
                icon: None,
                styled: false,
                merged_into: None,
            },
        );
        project
    }

    fn hold(&mut self, key: &Key, project: &str, source: Source, reason: Reason) -> Moved {
        let held = Held {
            project: project.to_owned(),
            source,
            reason,
        };
        let before = self.identifiers.insert(key.clone(), held);
        Moved {
            identifier: Identifier::from(key),
            project: before.as_ref().map(|held| held.project.clone()),
            source: before.as_ref().map(|held| held.source),
            reason: before.as_ref().map(|held| held.reason),
        }
    }

    /// Apply the rules to one sighting and return its project. Attaches what
    /// the evidence allows, creates a project for an address never seen, and
    /// records the rest as evidence for a suggestion.
    pub fn see(&mut self, sighting: &Sighting, id: &mut dyn FnMut() -> String) -> Option<String> {
        let folder = sighting.folder.as_ref().map(|path| Key {
            kind: Kind::Folder,
            node: sighting.node.clone(),
            value: path.clone(),
        });
        let folder_project = folder
            .as_ref()
            .and_then(|key| self.project_of(key))
            .map(str::to_owned);
        let Some(address) = &sighting.address else {
            // A folder alone belongs where it was attached, never to a
            // project found by its name or by a folder above it.
            return folder_project;
        };
        let address = Key {
            kind: Kind::Repository,
            node: String::new(),
            value: address.clone(),
        };
        let project = match self.project_of(&address) {
            Some(project) => project.to_owned(),
            None => self.place(
                &address,
                folder.as_ref(),
                folder_project.as_deref(),
                sighting,
                id,
            ),
        };
        if let Some(folder) = &folder {
            match self.project_of(folder) {
                None if !self.excluded(folder, &project) => {
                    let reason = if sighting.observed {
                        Reason::Checkout
                    } else {
                        Reason::SeenWithRepository
                    };
                    self.hold(folder, &project, Source::Detected, reason);
                }
                Some(other) if other != project => {
                    let earlier = (address.clone(), folder.clone(), Evidence::PreviousAddress);
                    if !self.evidence.contains(&earlier) {
                        self.evidence.insert((
                            address.clone(),
                            folder.clone(),
                            Evidence::SameFolderTwoProjects,
                        ));
                    }
                }
                _ => {}
            }
        }
        for remote in &sighting.remotes {
            if *remote != address.value {
                let remote = Key {
                    kind: Kind::Repository,
                    node: String::new(),
                    value: remote.clone(),
                };
                self.evidence
                    .insert((address.clone(), remote, Evidence::OtherRemote));
            }
        }
        Some(project)
    }

    /// The project of an address seen for the first time: its folder's, when
    /// the address continues that project's, else a new one.
    fn place(
        &mut self,
        address: &Key,
        folder: Option<&Key>,
        folder_project: Option<&str>,
        sighting: &Sighting,
        id: &mut dyn FnMut() -> String,
    ) -> String {
        let continued = folder_project.filter(|project| {
            let mut earlier = self.addresses(project).peekable();
            let none = earlier.peek().is_none();
            let renamed = earlier.any(|old| project::continues(old, &address.value));
            // A checkout that still has the old address as a remote is a
            // fork beside its upstream, not a rename.
            let fork = self
                .addresses(project)
                .any(|old| sighting.remotes.iter().any(|remote| remote == old));
            !self.excluded(address, project) && (none || renamed) && !fork
        });
        if let Some(project) = continued {
            self.hold(address, project, Source::Detected, Reason::SameFolder);
            if let Some(meta) = self.projects.get_mut(project)
                && !meta.named
            {
                project::name(&address.value).clone_into(&mut meta.name);
            }
            return project.to_owned();
        }
        let project = self.create(project::name(&address.value), id);
        self.hold(address, &project, Source::Detected, Reason::FirstSeen);
        if let (Some(folder), Some(_)) = (folder, folder_project) {
            self.evidence
                .insert((address.clone(), folder.clone(), Evidence::PreviousAddress));
        }
        project
    }

    /// The pairs to ask the person about: evidence whose two sides are in
    /// different projects and that no earlier answer covers, one per pair of
    /// projects.
    pub fn suggestions(&self) -> Vec<(&Key, &Key, Evidence)> {
        let mut asked: BTreeSet<(&str, &str)> = BTreeSet::new();
        let mut found = Vec::new();
        for (first, second, reason) in &self.evidence {
            let (Some(a), Some(b)) = (self.project_of(first), self.project_of(second)) else {
                continue;
            };
            if a == b || self.excluded(first, b) || self.excluded(second, a) {
                continue;
            }
            if asked.insert((a.min(b), a.max(b))) {
                found.push((first, second, *reason));
            }
        }
        found
    }
}
