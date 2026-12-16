//! Projects in the history database: the group's aliases and the names the
//! person gave. Which project a record belongs to is never stored: a read
//! resolves its scope through the aliases (`crate::projects::Aliases`).
//!
//! The service writes an alias by itself in one case, a rename: the same
//! folder on one machine seen under a new repository address that kept the
//! repository's name or its owner. Every alias is one row inserted only if
//! absent, so writers on different machines need no lock between them.
use super::{HistoryStore, database};
use crate::projects::chats::{Place, Resolver};
use crate::projects::{Aliases, Colour, Key, Kind, Reference, aliases::renames};
use crate::{AppError, records, shared::server::Identity};
use mash_model::project;
use sqlx::PgConnection;
use std::collections::{BTreeMap, HashMap};

mod change;
#[cfg(test)]
mod chat_tests;
mod listing;
pub(super) mod lookup;
mod reads;
#[cfg(test)]
mod tests;

pub(super) use reads::{Scoped, scoped, stamp};

fn kind(name: &str) -> Result<Kind, AppError> {
    Kind::parse(name).ok_or_else(|| AppError::database_data("invalid project alias kind"))
}

/// The group's aliases.
pub(super) async fn aliases(
    connection: &mut PgConnection,
    group: &str,
) -> Result<Aliases, AppError> {
    let rows: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT kind,node_id,value,project_key FROM mash.project_aliases WHERE group_id=$1",
    )
    .bind(group)
    .fetch_all(connection)
    .await
    .map_err(database)?;
    let mut found = Vec::new();
    for (name, node, value, project) in rows {
        let key = Key {
            kind: kind(&name)?,
            node,
            value,
        };
        // A label this build cannot read joins nothing.
        if let Some(project) = Key::of_label(&project) {
            found.push((key, project));
        }
    }
    Ok(Aliases::new(found))
}

type Described = (String, Option<String>, Option<String>, Option<String>);
type Stored = (String, String, Option<Vec<u8>>, Option<Vec<u8>>, i64);

/// What the person called the group's projects, by key.
async fn described(
    connection: &mut PgConnection,
    group: &str,
) -> Result<HashMap<String, Reference>, AppError> {
    let rows: Vec<Described> =
        sqlx::query_as("SELECT key,name,colour,icon FROM mash.projects WHERE group_id=$1")
            .bind(group)
            .fetch_all(connection)
            .await
            .map_err(database)?;
    Ok(rows
        .into_iter()
        .map(|(key, name, colour, icon)| {
            let unnamed = Key::of_label(&key).map(|key| key.name().to_owned());
            let reference = Reference {
                name: name.or(unnamed).unwrap_or_else(|| key.clone()),
                colour: colour.as_deref().and_then(Colour::parse),
                icon: icon.as_deref().and_then(icon_named),
                key: key.clone(),
            };
            (key, reference)
        })
        .collect())
}

impl HistoryStore {
    /// The group's aliases and project names, to name many chats' projects
    /// and select them by project.
    pub async fn project_resolver(&self, group: &str) -> Result<Resolver, AppError> {
        let mut connection = self.pool.acquire().await.map_err(database)?;
        let aliases = aliases(&mut connection, group).await?;
        Ok(Resolver::new(
            aliases,
            described(&mut connection, group).await?,
        ))
    }

    /// Every distinct place the group's chats were recorded in: a machine, a
    /// folder, its main checkout and a repository address, as stored.
    pub async fn chat_places(&self, group: &str) -> Result<Vec<Place>, AppError> {
        type Recorded = (String, Option<Vec<u8>>, Option<Vec<u8>>, Option<Vec<u8>>);
        let rows: Vec<Recorded> = sqlx::query_as("SELECT DISTINCT node_id,project,main_project,repository FROM mash.chats WHERE group_id=$1")
            .bind(group).fetch_all(&self.pool).await.map_err(database)?;
        Ok(rows
            .into_iter()
            .map(|(node, project, main_project, repository)| Place {
                node,
                project: text(project.as_ref()).map(str::to_owned),
                main_project: text(main_project.as_ref()).map(str::to_owned),
                repository: text(repository.as_ref()).map(str::to_owned),
            })
            .collect())
    }
}

/// A stored icon name as this build knows it; one it does not know is left
/// out.
fn icon_named(name: &str) -> Option<mash_model::topic_icon::TopicIcon> {
    serde_json::from_value(serde_json::Value::String(name.into())).ok()
}

/// One address seen in a folder, with when it was last seen there.
type Sighting = (Option<Vec<u8>>, Option<Vec<u8>>, i64);

fn text(bytes: Option<&Vec<u8>>) -> Option<&str> {
    bytes.and_then(|bytes| std::str::from_utf8(bytes).ok())
}

/// The address keys seen in `folder`, the one seen most recently last.
fn history(sightings: &[Sighting], folder: &str) -> Vec<String> {
    let mut seen: BTreeMap<String, i64> = BTreeMap::new();
    for (path, repository, at) in sightings {
        let here = text(path.as_ref()).and_then(project::folder);
        let address = text(repository.as_ref()).and_then(project::address);
        if let (Some(address), true) = (address, here.as_deref() == Some(folder)) {
            let last = seen.entry(address).or_insert(*at);
            *last = (*last).max(*at);
        }
    }
    let mut ordered: Vec<(i64, String)> = seen.into_iter().map(|(key, at)| (at, key)).collect();
    ordered.sort();
    ordered.into_iter().map(|(_, key)| key).collect()
}

/// Write the aliases a folder's addresses imply. A row that exists stays as
/// it is: what the person decided, and an address they detached, are never
/// overwritten.
async fn join(
    connection: &mut PgConnection,
    group: &str,
    addresses: &[String],
) -> Result<bool, AppError> {
    let mut changed = false;
    for (from, to) in renames(addresses) {
        changed |= sqlx::query("INSERT INTO mash.project_aliases(group_id,kind,node_id,value,project_key,source,created_at) VALUES($1,'repository','',$2,$3,'detected',$4) ON CONFLICT DO NOTHING")
            .bind(group).bind(from).bind(to).bind(super::records::now()?)
            .execute(&mut *connection).await.map_err(database)?.rows_affected() > 0;
    }
    Ok(changed)
}

/// After a chat is written: if its folder has now been seen under more than
/// one address on this machine, join the earlier ones that were renamed.
pub(super) async fn chat(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<(), AppError> {
    lookup::lock(connection, &identity.group_id).await?;
    let sightings: Vec<Sighting> = sqlx::query_as("SELECT o.project,o.repository,max(coalesce(o.updated_at,o.created_at,0)) FROM mash.chats c JOIN mash.chats o ON o.group_id=c.group_id AND o.node_id=c.node_id AND o.project=c.project WHERE c.group_id=$1 AND c.node_id=$2 AND c.id=$3 AND c.repository IS NOT NULL AND o.repository IS NOT NULL GROUP BY 1,2")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id)
        .fetch_all(&mut *connection).await.map_err(database)?;
    let Some(folder) = sightings
        .first()
        .and_then(|(path, ..)| text(path.as_ref()))
        .and_then(project::folder)
    else {
        return lookup::chat(connection, identity, id).await;
    };
    let addresses = history(&sightings, &folder);
    if addresses.len() > 1 && join(connection, &identity.group_id, &addresses).await? {
        return lookup::refresh(connection, &identity.group_id).await;
    }
    lookup::chat(connection, identity, id).await
}

impl HistoryStore {
    /// Join the renames stored chats show, for every group: once when the
    /// service starts, for chats stored before projects existed.
    pub async fn detect_renames(&self) -> Result<(), AppError> {
        let groups: Vec<String> =
            sqlx::query_scalar("SELECT DISTINCT group_id FROM mash.machines ORDER BY group_id")
                .fetch_all(&self.pool)
                .await
                .map_err(database)?;
        for group in groups {
            let mut transaction = self.pool.begin().await.map_err(database)?;
            lookup::lock(&mut transaction, &group).await?;
            let rows: Vec<Stored> = sqlx::query_as("SELECT c.group_id,c.node_id,c.project,c.repository,max(coalesce(c.updated_at,c.created_at,0)) FROM mash.chats c WHERE c.group_id=$1 AND c.repository IS NOT NULL AND c.project IS NOT NULL AND EXISTS(SELECT 1 FROM mash.chats o WHERE o.group_id=c.group_id AND o.node_id=c.node_id AND o.project=c.project AND o.repository IS DISTINCT FROM c.repository AND o.repository IS NOT NULL) GROUP BY 1,2,3,4")
            .bind(&group).fetch_all(&mut *transaction).await.map_err(database)?;
            let mut folders: BTreeMap<(String, String, String), Vec<Sighting>> = BTreeMap::new();
            for (group, node, path, repository, at) in rows {
                let Some(folder) = text(path.as_ref()).and_then(project::folder) else {
                    continue;
                };
                folders
                    .entry((group, node, folder))
                    .or_default()
                    .push((path, repository, at));
            }
            for ((found, _, folder), sightings) in &folders {
                if *found == group {
                    join(&mut transaction, &group, &history(sightings, folder)).await?;
                }
            }
            // Includes schema-35 backfill and normalization version changes.
            lookup::refresh(&mut transaction, &group).await?;
            transaction.commit().await.map_err(database)?;
        }
        Ok(())
    }
}

/// Forgetting a chat or a record also forgets a rename only it showed: a
/// detected alias whose address no retained chat or record names any more.
/// What the person joined stays until they detach it.
pub(super) async fn prune(connection: &mut PgConnection, group: &str) -> Result<(), AppError> {
    lookup::lock(connection, group).await?;
    let detected: Vec<String> = sqlx::query_scalar("SELECT value FROM mash.project_aliases WHERE group_id=$1 AND kind='repository' AND source='detected'")
        .bind(group).fetch_all(&mut *connection).await.map_err(database)?;
    if detected.is_empty() {
        return lookup::refresh(connection, group).await;
    }
    let mut named: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let repositories: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT DISTINCT repository FROM mash.chats WHERE group_id=$1 AND repository IS NOT NULL",
    )
    .bind(group)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    named.extend(
        repositories
            .iter()
            .filter_map(|bytes| text(Some(bytes)).and_then(project::address)),
    );
    let scopes: Vec<String> = sqlx::query_scalar("SELECT DISTINCT scope FROM mash.records WHERE group_id=$1 AND NOT forgotten AND scope LIKE '{_kind_:_repository_%'")
        .bind(group).fetch_all(&mut *connection).await.map_err(database)?;
    for scope in scopes {
        if let Ok(records::Scope::Repository { identity }) = records::decode(&scope) {
            named.extend(project::address(&identity));
        }
    }
    let gone: Vec<String> = detected
        .into_iter()
        .filter(|address| !named.contains(address))
        .collect();
    if !gone.is_empty() {
        sqlx::query("DELETE FROM mash.project_aliases WHERE group_id=$1 AND kind='repository' AND source='detected' AND value=ANY($2)")
            .bind(group).bind(&gone).execute(&mut *connection).await.map_err(database)?;
    }
    lookup::refresh(connection, group).await
}
