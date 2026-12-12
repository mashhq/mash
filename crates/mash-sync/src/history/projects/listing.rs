//! The group's projects as answers show them, and the folders worth a look.
use super::{HistoryStore, aliases, database, described, kind, text};
use crate::projects::{
    Alias, Case, Identifier, Key, Kind, LIMIT, List, Listing, Project, Reference, Seen, Source,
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

impl HistoryStore {
    /// Every project the group's chats, records or aliases name, the one
    /// with most records first.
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
        let chats: Vec<(String, Option<Vec<u8>>, Option<Vec<u8>>, i64, i64)> = sqlx::query_as("SELECT node_id,project,repository,count(*),max(coalesce(updated_at,created_at,0)) FROM mash.chats WHERE group_id=$1 GROUP BY 1,2,3")
            .bind(group).fetch_all(&mut *transaction).await.map_err(database)?;
        transaction.commit().await.map_err(database)?;

        let mut held: BTreeMap<String, Held> = BTreeMap::new();
        for (node, scope, count) in scopes {
            let key = records::decode::<records::Scope>(&scope)
                .ok()
                .and_then(|scope| Key::of_scope(&scope, &node));
            if let Some(project) = key.and_then(|key| known.project_of(&key)) {
                held.entry(project).or_default().records += u64::try_from(count).unwrap_or(0);
            }
        }
        // A folder's chats, by the project each address belongs to.
        let mut folders: BTreeMap<(String, String), BTreeMap<String, i64>> = BTreeMap::new();
        for (node, path, repository, count, at) in chats {
            let folder = text(path.as_ref()).and_then(project::folder);
            let address = text(repository.as_ref()).and_then(project::address);
            let key = match (&address, &folder) {
                (Some(address), _) => Key::repository(address),
                (None, Some(folder)) => Key::folder(&node, folder),
                (None, None) => None,
            };
            let Some(project) = key.and_then(|key| known.project_of(&key)) else {
                continue;
            };
            held.entry(project.clone()).or_default().chats += u64::try_from(count).unwrap_or(0);
            if let (Some(_), Some(folder)) = (address, folder) {
                let seen = folders.entry((node, folder)).or_default();
                let last = seen.entry(project).or_insert(at);
                *last = (*last).max(at);
            }
        }
        let mut members: BTreeMap<String, Vec<Alias>> = BTreeMap::new();
        for (name, node, value, source, created_at) in rows {
            let key = Key {
                kind: kind(&name)?,
                node,
                value,
            };
            let Some(project) = known.project_of(&key) else {
                continue;
            };
            let entry = members.entry(project.clone()).or_default();
            // A row naming its own address only says it stands alone.
            if !(key.kind == Kind::Repository && key.value == project) {
                entry.push(Alias {
                    identifier: shown(&key, policy),
                    source: Source::parse(&source),
                    created_at,
                });
            }
        }
        let keys: BTreeSet<String> = held
            .keys()
            .chain(members.keys())
            .chain(named.keys())
            .cloned()
            .collect();
        let mut projects: Vec<Project> = keys
            .into_iter()
            .map(|key| {
                let reference = named
                    .get(&key)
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
                    key: policy.text(&key),
                }
            })
            .collect();
        projects.sort_by(|a, b| {
            (b.records, b.chats)
                .cmp(&(a.records, a.chats))
                .then_with(|| a.key.cmp(&b.key))
        });
        let records_of: BTreeMap<String, u64> = projects
            .iter()
            .map(|project| (project.key.clone(), project.records))
            .collect();
        let mut cases: Vec<Case> = folders
            .into_iter()
            .filter(|(_, seen)| seen.len() > 1)
            .map(|((node_id, folder), seen)| {
                let mut ordered: Vec<(i64, String)> =
                    seen.into_iter().map(|(key, at)| (at, key)).collect();
                ordered.sort();
                Case {
                    node_id,
                    folder: policy.text(&folder),
                    projects: ordered
                        .into_iter()
                        .map(|(_, key)| {
                            let key = policy.text(&key);
                            Seen {
                                records: records_of.get(&key).copied().unwrap_or(0),
                                key,
                            }
                        })
                        .collect(),
                }
            })
            .collect();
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

fn shown(key: &Key, policy: crate::redaction::Policy) -> Identifier {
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
