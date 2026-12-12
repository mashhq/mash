//! The person's decisions about projects, from any machine of the group,
//! and a client saying which checkout it is in. Each is one row.
use super::{HistoryStore, Sighting, aliases, database, history, join, reads};
use crate::projects::{Change, Changed, Key, Kind, Observed, Place, valid_icon, valid_name};
use crate::{AppError, records, shared::server::Identity};
use mash_model::project;

fn repository(value: &str) -> Key {
    Key {
        kind: Kind::Repository,
        node: String::new(),
        value: value.to_owned(),
    }
}

fn address(text: &str) -> Result<String, AppError> {
    project::address(text).ok_or_else(|| {
        AppError::usage(
            "a project is named by its repository address, such as github.com/owner/name",
        )
    })
}

impl HistoryStore {
    pub async fn change_project(
        &self,
        identity: &Identity,
        change: &Change,
    ) -> Result<Changed, AppError> {
        let group = &identity.group_id;
        let mut transaction = self.write(identity).await?;
        let now = super::super::records::now()?;
        let known = aliases(&mut transaction, group).await?;
        let (changed, subject) = match change {
            Change::Join {
                identifier,
                project,
            } => {
                let key = identifier.key()?;
                let target = address(project)?;
                let ends = known.project_of(&repository(&target));
                if key.kind == Kind::Repository
                    && (key.value == target || ends.as_deref() == Some(key.value.as_str()))
                {
                    return Err(AppError::usage(
                        "that address already is this project, or the project is part of it; detach it first",
                    ));
                }
                let same = known.get(&key) == Some(target.as_str());
                sqlx::query("INSERT INTO mash.project_aliases(group_id,kind,node_id,value,project_key,source,created_at) VALUES($1,$2,$3,$4,$5,'confirmed',$6) ON CONFLICT (group_id,kind,node_id,value) DO UPDATE SET project_key=excluded.project_key,source='confirmed',created_at=CASE WHEN mash.project_aliases.project_key=excluded.project_key THEN mash.project_aliases.created_at ELSE excluded.created_at END")
                    .bind(group).bind(key.kind.name()).bind(&key.node).bind(&key.value).bind(&target).bind(now)
                    .execute(&mut *transaction).await.map_err(database)?;
                (!same, repository(&target))
            }
            Change::Detach { identifier } => {
                let key = identifier.key()?;
                let row = known.get(&key).map(str::to_owned);
                let changed = match (key.kind, row) {
                    (_, None) => false,
                    (Kind::Folder, Some(_)) => {
                        sqlx::query("DELETE FROM mash.project_aliases WHERE group_id=$1 AND kind='folder' AND node_id=$2 AND value=$3")
                            .bind(group).bind(&key.node).bind(&key.value)
                            .execute(&mut *transaction).await.map_err(database)?;
                        true
                    }
                    (Kind::Repository, Some(target)) if target == key.value => false,
                    // The address stands alone, and the row says so: a
                    // rename seen again does not join it back.
                    (Kind::Repository, Some(_)) => {
                        sqlx::query("UPDATE mash.project_aliases SET project_key=value,source='confirmed',created_at=$3 WHERE group_id=$1 AND kind='repository' AND node_id='' AND value=$2")
                            .bind(group).bind(&key.value).bind(now)
                            .execute(&mut *transaction).await.map_err(database)?;
                        true
                    }
                };
                (changed, key)
            }
            Change::Describe {
                project,
                name,
                colour,
                icon,
            } => {
                let name = name.as_deref().map(valid_name).transpose()?;
                if let Some(icon) = icon {
                    valid_icon(icon)?;
                }
                // The project the address belongs to is the one described.
                let key = known
                    .project_of(&repository(&address(project)?))
                    .unwrap_or_default();
                let colour = colour.map(crate::projects::Colour::name);
                let done = if name.is_none() && colour.is_none() && icon.is_none() {
                    sqlx::query("DELETE FROM mash.projects WHERE group_id=$1 AND key=$2")
                        .bind(group)
                        .bind(&key)
                        .execute(&mut *transaction)
                        .await
                } else {
                    sqlx::query("INSERT INTO mash.projects(group_id,key,name,colour,icon,created_at,updated_at) VALUES($1,$2,$3,$4,$5,$6,$6) ON CONFLICT (group_id,key) DO UPDATE SET name=excluded.name,colour=excluded.colour,icon=excluded.icon,updated_at=excluded.updated_at WHERE (mash.projects.name,mash.projects.colour,mash.projects.icon) IS DISTINCT FROM (excluded.name,excluded.colour,excluded.icon)")
                        .bind(group).bind(&key).bind(name).bind(colour).bind(icon).bind(now)
                        .execute(&mut *transaction).await
                };
                (
                    done.map_err(database)?.rows_affected() > 0,
                    repository(&key),
                )
            }
        };
        let project = reads::of_key(&mut transaction, group, &subject).await?;
        transaction.commit().await.map_err(database)?;
        Ok(Changed { project, changed })
    }

    /// A client's checkout. If its folder's chats ran under an earlier
    /// address that the checkout's origin continues, the rename is joined
    /// now, before any chat under the new address is indexed.
    pub async fn observe_place(
        &self,
        identity: &Identity,
        place: &Place,
        policy: crate::redaction::Policy,
    ) -> Result<Observed, AppError> {
        records::bounded_text(&place.folder, 4096, "folder")?;
        if let Some(origin) = &place.origin {
            records::bounded_text(origin, 2048, "repository address")?;
        }
        // A linked worktree is its main checkout.
        let folder = place.main_folder.as_deref().unwrap_or(&place.folder);
        let Some(folder) = project::folder(folder) else {
            return Err(AppError::usage("a place's folder is an absolute path"));
        };
        let group = &identity.group_id;
        let origin = place.origin.as_deref().and_then(project::address);
        let mut transaction = self.write(identity).await?;
        if let Some(origin) = &origin {
            let sightings: Vec<Sighting> = sqlx::query_as("SELECT project,repository,max(coalesce(updated_at,created_at,0)) FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND repository IS NOT NULL AND project IS NOT NULL GROUP BY 1,2")
                .bind(group).bind(&identity.node_id)
                .fetch_all(&mut *transaction).await.map_err(database)?;
            let mut addresses = history(&sightings, &folder);
            // The checkout's own address is the newest there is.
            addresses.retain(|address| address != origin);
            addresses.push(origin.clone());
            if addresses.len() > 1 {
                join(&mut transaction, group, &addresses).await?;
            }
        }
        let key = match &origin {
            Some(origin) => repository(origin),
            None => Key {
                kind: Kind::Folder,
                node: identity.node_id.clone(),
                value: folder,
            },
        };
        let known = aliases(&mut transaction, group).await?;
        let project = reads::of_key(&mut transaction, group, &key).await?;
        transaction.commit().await.map_err(database)?;
        let also = project.as_ref().map_or_else(Vec::new, |project| {
            known
                .members(&project.key)
                .into_iter()
                .filter(|member| member.kind == Kind::Repository)
                .filter(|member| Some(&member.value) != origin.as_ref())
                .map(|member| policy.text(&member.value))
                .chain((Some(&project.key) != origin.as_ref()).then(|| policy.text(&project.key)))
                .collect()
        });
        Ok(Observed { project, also })
    }
}
