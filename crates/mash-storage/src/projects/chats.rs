//! Which project a chat belongs to, and which chats a project filter
//! selects. A chat's project is its repository address; a chat without one
//! belongs to its main checkout's folder, or its own, on its machine. Each is
//! followed through the group's aliases, as a record's scope is.
use super::{Aliases, Key, Reference};
use crate::AppError;
use crate::search_filter::Filter;
use crate::search_results::ChatMetadata;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What identifies a chat's project before the aliases are followed.
pub fn of_chat(
    node: &str,
    project: Option<&str>,
    main_project: Option<&str>,
    repository: Option<&str>,
) -> Option<Key> {
    repository
        .and_then(Key::repository)
        .or_else(|| main_project.and_then(|folder| Key::folder(node, folder)))
        .or_else(|| project.and_then(|folder| Key::folder(node, folder)))
}

/// One group's aliases and the names the person gave its projects, read
/// once to resolve many chats.
#[derive(Debug, Clone, Default)]
pub struct Resolver {
    aliases: Aliases,
    described: HashMap<String, Reference>,
}

impl Resolver {
    pub fn new(aliases: Aliases, described: HashMap<String, Reference>) -> Self {
        Self { aliases, described }
    }

    /// The project an address or folder belongs to, as answers show it.
    pub fn reference(&self, key: &Key) -> Reference {
        let project = self.aliases.project_of(key);
        self.described
            .get(&project.label())
            .cloned()
            .unwrap_or_else(|| Reference::unnamed(&project))
    }

    /// Name a chat's project in its metadata, before anything is masked.
    pub fn stamp(&self, node: &str, metadata: &mut ChatMetadata) {
        let key = of_chat(
            node,
            metadata.project.as_deref(),
            metadata.main_project.as_deref(),
            metadata.repository.as_deref(),
        );
        let reference = key.map(|key| self.reference(&key));
        metadata.project_key = reference.as_ref().map(|project| project.key.clone());
        metadata.project_name = reference.map(|project| project.name);
    }

    /// What a project filter's values select.
    pub fn selector(&self, values: &[String]) -> Selector {
        let wanted = values
            .iter()
            .map(|value| {
                if let Some(folder) = mash_model::project::folder(value) {
                    Wanted::Folder(folder)
                } else if let Some(key) = Key::of_label(value) {
                    Wanted::Project(self.aliases.project_of(&key).label())
                } else {
                    Wanted::Name(value.trim().to_owned())
                }
            })
            .collect();
        Selector { wanted }
    }
}

enum Wanted {
    /// Exactly this working directory, on any machine.
    Folder(String),
    /// A project's key.
    Project(String),
    /// A project's name, or its repository's or folder's, in any case.
    Name(String),
}

/// A project filter: whether a chat's folder and project match one of its
/// values.
pub struct Selector {
    wanted: Vec<Wanted>,
}

impl Selector {
    pub fn admits(&self, folder: Option<&str>, project: Option<&Reference>) -> bool {
        let folder = folder.and_then(mash_model::project::folder);
        self.wanted.iter().any(|wanted| match wanted {
            Wanted::Folder(wanted) => folder.as_deref() == Some(wanted.as_str()),
            Wanted::Project(key) => project.is_some_and(|project| project.key == *key),
            Wanted::Name(name) => project.is_some_and(|project| {
                project.name.eq_ignore_ascii_case(name)
                    || Key::of_label(&project.key)
                        .is_some_and(|key| key.name().eq_ignore_ascii_case(name))
            }),
        })
    }

    /// Whether a chat whose project is already stamped matches.
    pub fn admits_chat(&self, metadata: &ChatMetadata) -> bool {
        let project = metadata
            .project_key
            .as_ref()
            .zip(metadata.project_name.as_ref())
            .map(|(key, name)| Reference {
                key: key.clone(),
                name: name.clone(),
                colour: None,
                icon: None,
            });
        self.admits(metadata.project.as_deref(), project.as_ref())
    }
}

/// One stored combination of a chat's machine, folder, main checkout and
/// repository address, as they were recorded.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub node: String,
    pub project: Option<String>,
    pub main_project: Option<String>,
    pub repository: Option<String>,
}

/// The most conditions a resolved project may put into a search filter,
/// leaving room in the filter's limit of 128 for the rest of it.
const MOST: usize = 96;
/// The most values one condition carries, as the filter allows.
const VALUES: usize = 100;

/// Replace every project condition in `filter` with the stored addresses and
/// folders its projects are known by: a chat matches when its recorded
/// address is one of the project's, or, on one machine, when it has none of
/// the addresses Mash recognises and was recorded in one of the project's
/// folders. Search documents carry what the chat recorded, so nothing in
/// the search index depends on the aliases.
pub fn expand(filter: Filter, resolver: &Resolver, places: &[Place]) -> Result<Filter, AppError> {
    Ok(match filter {
        Filter::All(children) => Filter::All(expand_all(children, resolver, places)?),
        Filter::Any(children) => Filter::Any(expand_all(children, resolver, places)?),
        Filter::Not(child) => Filter::Not(Box::new(expand(*child, resolver, places)?)),
        Filter::InProject(values) => conditions(&resolver.selector(&values), resolver, places)?,
        other => other,
    })
}

/// Whether a filter names a project the service must resolve.
pub fn names_project(filter: &Filter) -> bool {
    match filter {
        Filter::All(children) | Filter::Any(children) => children.iter().any(names_project),
        Filter::Not(child) => names_project(child),
        Filter::InProject(_) => true,
        _ => false,
    }
}

fn expand_all(
    children: Vec<Filter>,
    resolver: &Resolver,
    places: &[Place],
) -> Result<Vec<Filter>, AppError> {
    children
        .into_iter()
        .map(|child| expand(child, resolver, places))
        .collect()
}

fn conditions(
    selector: &Selector,
    resolver: &Resolver,
    places: &[Place],
) -> Result<Filter, AppError> {
    let mut addresses = BTreeSet::new();
    let mut folders: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for place in places {
        let key = of_chat(
            &place.node,
            place.project.as_deref(),
            place.main_project.as_deref(),
            place.repository.as_deref(),
        );
        let reference = key.as_ref().map(|key| resolver.reference(key));
        if !selector.admits(place.project.as_deref(), reference.as_ref()) {
            continue;
        }
        let address = place
            .repository
            .as_deref()
            .filter(|raw| Key::repository(raw).is_some());
        match (address, place.project.as_deref()) {
            (Some(address), _) => {
                addresses.insert(address);
            }
            (None, Some(folder)) => {
                folders.entry(&place.node).or_default().insert(folder);
            }
            (None, None) => {}
        }
    }
    let mut any = chunks(&addresses, Filter::Repository);
    for (node, chosen) in folders {
        // Chats in the folder that recorded another address belong to that
        // address's project.
        let others: BTreeSet<&str> = places
            .iter()
            .filter(|place| {
                place.node == node && place.project.as_deref().is_some_and(|p| chosen.contains(p))
            })
            .filter_map(|place| place.repository.as_deref())
            .filter(|raw| Key::repository(raw).is_some())
            .collect();
        let mut all = vec![
            Filter::Node(vec![node.to_owned()]),
            Filter::Any(chunks(&chosen, Filter::Project)),
        ];
        if !others.is_empty() {
            all.push(Filter::Not(Box::new(Filter::Any(chunks(
                &others,
                Filter::Repository,
            )))));
        }
        any.push(Filter::All(all));
    }
    let filter = Filter::Any(any);
    if count(&filter) > MOST {
        return Err(AppError::usage(
            "that project is known by too many addresses and folders to filter a search by; name one folder or address instead",
        ));
    }
    Ok(filter)
}

fn chunks(values: &BTreeSet<&str>, condition: fn(Vec<String>) -> Filter) -> Vec<Filter> {
    let values: Vec<String> = values.iter().map(|value| (*value).to_owned()).collect();
    values
        .chunks(VALUES)
        .map(|chunk| condition(chunk.to_vec()))
        .collect()
}

fn count(filter: &Filter) -> usize {
    1 + match filter {
        Filter::All(children) | Filter::Any(children) => children.iter().map(count).sum(),
        Filter::Not(child) => count(child),
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
