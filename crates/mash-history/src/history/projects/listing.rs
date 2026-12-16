//! The group's projects as answers show them, and the folders worth a look.
use super::{HistoryStore, aliases, database, described, kind, text};
use crate::projects::{
    Alias, Aliases, Case, Identifier, Key, Kind, LIMIT, List, Listing, Project, Reference, Seen,
    Source,
};
use crate::{AppError, records, shared::server::Identity};
use mash_model::project;
use std::collections::{BTreeMap, BTreeSet};

/// What a project holds, counted while the group's rows are read.
#[derive(Default)]
struct Held {
    chats: u64,
    records: u64,
}

/// One machine's chats in one folder under one address: how many, and when
/// the last one was.
type Chats = (
    String,
    Option<Vec<u8>>,
    Option<Vec<u8>>,
    Option<Vec<u8>>,
    i64,
    i64,
);
/// The projects a folder's chats ran under, each with its last chat's time.
type Folders = BTreeMap<(String, String), BTreeMap<Key, i64>>;

impl HistoryStore {
    /// Every project that holds a record, has an alias or was described,
    /// the one with most records first.
    pub async fn list_projects(
        &self,
        identity: &Identity,
        _request: &List,
        policy: crate::redaction::Policy,
    ) -> Result<Listing, AppError> {
        let group = &identity.group_id;
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let known = aliases(&mut transaction, group).await?;
        let named = described(&mut transaction, group).await?;
        let rows: Vec<(String, String, String, String, i64)> = sqlx::query_as("SELECT kind,node_id,value,source,created_at FROM mash.project_aliases WHERE group_id=$1 ORDER BY kind DESC,created_at,node_id,value")
            .bind(group).fetch_all(&mut *transaction).await.map_err(database)?;
        let scopes: Vec<(String, String, i64)> = sqlx::query_as("SELECT node_id,scope,count(*) FROM mash.records WHERE group_id=$1 AND NOT forgotten AND (scope LIKE '{_kind_:_repository_%' OR scope LIKE '{_kind_:_local_project_%') GROUP BY 1,2")
            .bind(group).fetch_all(&mut *transaction).await.map_err(database)?;
        let chats: Vec<Chats> = sqlx::query_as("SELECT node_id,project,main_project,repository,count(*),max(coalesce(updated_at,created_at,0)) FROM mash.chats WHERE group_id=$1 GROUP BY 1,2,3,4")
            .bind(group).fetch_all(&mut *transaction).await.map_err(database)?;
        transaction.commit().await.map_err(database)?;

        let mut held: BTreeMap<Key, Held> = BTreeMap::new();
        let mut shown: BTreeSet<Key> = BTreeSet::new();
        for (node, scope, count) in scopes {
            let key = records::decode::<records::Scope>(&scope)
                .ok()
                .and_then(|scope| Key::of_scope(&scope, &node));
            if let Some(key) = key {
                let project = known.project_of(&key);
                held.entry(project.clone()).or_default().records +=
                    u64::try_from(count).unwrap_or(0);
                shown.insert(project);
            }
        }
        let folders = count_chats(&known, chats, &mut held);
        let mut members: BTreeMap<Key, Vec<Alias>> = BTreeMap::new();
        for (name, node, value, source, created_at) in rows {
            let key = Key {
                kind: kind(&name)?,
                node,
                value,
            };
            let project = known.project_of(&key);
            shown.insert(project.clone());
            // A row naming its own address only says it stands alone.
            if key != project {
                members.entry(project).or_default().push(Alias {
                    identifier: identifier(&key, policy),
                    source: Source::parse(&source),
                    created_at,
                });
            }
        }
        shown.extend(named.keys().filter_map(|label| Key::of_label(label)));
        let mut projects: Vec<Project> = shown
            .into_iter()
            .map(|key| {
                let reference = named
                    .get(&key.label())
                    .cloned()
                    .unwrap_or_else(|| Reference::unnamed(&key));
                let counted = held.remove(&key).unwrap_or_default();
                Project {
                    name: reference.name,
                    colour: reference.colour,
                    icon: reference.icon,
                    aliases: members.remove(&key).unwrap_or_default(),
                    chats: counted.chats,
                    records: counted.records,
                    key: policy.text(&key.label()),
                }
            })
            .collect();
        projects.sort_by(|a, b| {
            (b.records, b.chats)
                .cmp(&(a.records, a.chats))
                .then_with(|| a.key.cmp(&b.key))
        });
        let mut cases = worth_a_look(folders, &projects, policy);
        let truncated = projects.len() > LIMIT || cases.len() > LIMIT;
        projects.truncate(LIMIT);
        cases.truncate(LIMIT);
        Ok(Listing {
            projects,
            cases,
            truncated,
        })
    }
}

/// The folders whose chats ran under more than one project, each with its
/// projects in the order they were last seen there.
fn worth_a_look(
    folders: Folders,
    projects: &[Project],
    policy: crate::redaction::Policy,
) -> Vec<Case> {
    let records_of: BTreeMap<&str, u64> = projects
        .iter()
        .map(|project| (project.key.as_str(), project.records))
        .collect();
    folders
        .into_iter()
        .filter(|(_, seen)| seen.len() > 1)
        .map(|((node_id, folder), seen)| {
            let mut ordered: Vec<(i64, Key)> =
                seen.into_iter().map(|(key, at)| (at, key)).collect();
            ordered.sort();
            let projects = ordered
                .into_iter()
                .map(|(_, key)| {
                    let key = policy.text(&key.label());
                    Seen {
                        records: records_of.get(key.as_str()).copied().unwrap_or(0),
                        key,
                    }
                })
                .collect();
            Case {
                node_id,
                folder: policy.text(&folder),
                projects,
            }
        })
        .collect()
}

/// Count each project's chats, and note which projects each folder's chats
/// ran under.
fn count_chats(known: &Aliases, chats: Vec<Chats>, held: &mut BTreeMap<Key, Held>) -> Folders {
    let mut folders = Folders::new();
    for (node, path, main, repository, count, at) in chats {
        let folder = text(path.as_ref()).and_then(project::folder);
        let address = text(repository.as_ref()).and_then(project::address);
        let key = crate::projects::chats::of_chat(
            &node,
            text(path.as_ref()),
            text(main.as_ref()),
            text(repository.as_ref()),
        );
        let Some(project) = key.map(|key| known.project_of(&key)) else {
            continue;
        };
        held.entry(project.clone()).or_default().chats += u64::try_from(count).unwrap_or(0);
        if let (Some(_), Some(folder)) = (address, folder) {
            let seen = folders.entry((node, folder)).or_default();
            let last = seen.entry(project).or_insert(at);
            *last = (*last).max(at);
        }
    }
    folders
}

fn identifier(key: &Key, policy: crate::redaction::Policy) -> Identifier {
    match key.kind {
        Kind::Repository => Identifier::Repository {
            address: policy.text(&key.value),
        },
        Kind::Folder => Identifier::Folder {
            node_id: key.node.clone(),
            path: policy.text(&key.value),
        },
    }
}
