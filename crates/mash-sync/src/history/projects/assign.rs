//! The project of one chat or record, derived when it is written, inside
//! the writer's own machine-locked transaction.
use super::{database, lock, new_id, state};
use crate::projects::{Key, Kind, rules::Registry, rules::Sighting};
use crate::{AppError, records, shared::server::Identity};
use mash_model::project;
use sqlx::PgConnection;

/// What a chat's uploaded facts say about where it ran.
#[derive(sqlx::FromRow)]
pub(super) struct Facts {
    pub(super) node_id: String,
    pub(super) project: Option<Vec<u8>>,
    pub(super) repository: Option<Vec<u8>>,
    pub(super) checkout_root: Option<Vec<u8>>,
    pub(super) checkout_main: Option<Vec<u8>>,
}

impl Facts {
    /// A repository address, when the agent recorded one; some record the
    /// checkout's folder there instead, which is then the chat's folder. A
    /// linked worktree is its main checkout.
    pub(super) fn sighting(&self) -> Sighting {
        let text = |bytes: &Option<Vec<u8>>| {
            bytes
                .as_deref()
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
                .map(str::to_owned)
        };
        let repository = text(&self.repository);
        let folder = [
            text(&self.checkout_main),
            text(&self.checkout_root),
            repository.clone(),
            text(&self.project),
        ]
        .into_iter()
        .flatten()
        .find_map(|path| project::folder(&path));
        Sighting {
            node: self.node_id.clone(),
            address: repository.as_deref().and_then(project::address),
            folder,
            ..Sighting::default()
        }
    }
}

/// The project a sighting belongs to. Reads only when every identifier it
/// names is known; otherwise applies the rules under the group's lock.
pub(super) async fn resolve(
    connection: &mut PgConnection,
    group: &str,
    sighting: &Sighting,
) -> Result<Option<String>, AppError> {
    let folder = match &sighting.folder {
        Some(path) => Some(held(connection, group, Kind::Folder, &sighting.node, path).await?),
        None => None,
    };
    let Some(address) = &sighting.address else {
        return Ok(folder.flatten());
    };
    let known = held(connection, group, Kind::Repository, "", address).await?;
    // Nothing new to attach or to note: the address decides.
    if let Some(project) = &known
        && sighting.remotes.is_empty()
        && folder
            .as_ref()
            .is_none_or(|folder| folder.as_ref() == Some(project))
    {
        return Ok(known);
    }
    lock(connection, group).await?;
    let before = state::load(connection, group).await?;
    let mut after = before.clone();
    let mut failed = None;
    let project = after.see(sighting, &mut || {
        new_id().unwrap_or_else(|error| {
            failed = Some(error);
            String::new()
        })
    });
    if let Some(error) = failed {
        return Err(error);
    }
    if state::save(
        connection,
        group,
        &before,
        &after,
        crate::history::records::now()?,
    )
    .await?
    {
        if !sighting.node.is_empty() {
            settle(connection, group, &sighting.node, &after).await?;
        }
        state::bump(connection, group).await?;
    }
    Ok(project)
}

/// A folder newly attached on a machine gives that machine's earlier chats
/// and folder-scoped records without a project theirs. The caller holds the
/// machine.
async fn settle(
    connection: &mut PgConnection,
    group: &str,
    node: &str,
    registry: &Registry,
) -> Result<(), AppError> {
    let facts: Vec<Facts> = sqlx::query_as("SELECT DISTINCT node_id,project,repository,checkout_root,checkout_main FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND project_id IS NULL")
        .bind(group).bind(node).fetch_all(&mut *connection).await.map_err(database)?;
    for fact in facts {
        let Some(project) = registry.lookup(&fact.sighting()) else {
            continue;
        };
        sqlx::query("UPDATE mash.chats c SET project_id=$3 WHERE c.group_id=$1 AND c.node_id=$2 AND c.project_id IS NULL AND c.project IS NOT DISTINCT FROM $4 AND c.repository IS NOT DISTINCT FROM $5 AND c.checkout_root IS NOT DISTINCT FROM $6 AND c.checkout_main IS NOT DISTINCT FROM $7 AND NOT EXISTS(SELECT 1 FROM mash.chats p WHERE p.group_id=c.group_id AND p.node_id=c.node_id AND p.id=c.parent_chat_id)")
            .bind(group).bind(node).bind(project).bind(&fact.project).bind(&fact.repository)
            .bind(&fact.checkout_root).bind(&fact.checkout_main)
            .execute(&mut *connection).await.map_err(database)?;
    }
    sqlx::query("UPDATE mash.chats c SET project_id=p.project_id FROM mash.chats p WHERE c.group_id=$1 AND c.node_id=$2 AND p.group_id=c.group_id AND p.node_id=c.node_id AND p.id=c.parent_chat_id AND c.project_id IS DISTINCT FROM p.project_id")
        .bind(group).bind(node).execute(&mut *connection).await.map_err(database)?;
    let scopes: Vec<String> = sqlx::query_scalar("SELECT DISTINCT scope FROM mash.records WHERE group_id=$1 AND node_id=$2 AND project_id IS NULL AND NOT forgotten")
        .bind(group).bind(node).fetch_all(&mut *connection).await.map_err(database)?;
    for text in scopes {
        let project = match records::decode::<records::Scope>(&text) {
            Ok(records::Scope::Chat { id }) => {
                let found: Option<Option<String>> = sqlx::query_scalar(
                    "SELECT project_id FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3",
                )
                .bind(group)
                .bind(node)
                .bind(id)
                .fetch_optional(&mut *connection)
                .await
                .map_err(database)?;
                found.flatten()
            }
            Ok(scope) => Key::of_scope(&scope, node)
                .and_then(|key| registry.project_of(&key).map(str::to_owned)),
            Err(_) => None,
        };
        if let Some(project) = project {
            sqlx::query("UPDATE mash.records SET project_id=$4 WHERE group_id=$1 AND node_id=$2 AND scope=$3 AND NOT forgotten AND project_id IS NULL")
                .bind(group).bind(node).bind(&text).bind(project)
                .execute(&mut *connection).await.map_err(database)?;
        }
    }
    Ok(())
}

async fn held(
    connection: &mut PgConnection,
    group: &str,
    kind: Kind,
    node: &str,
    value: &str,
) -> Result<Option<String>, AppError> {
    sqlx::query_scalar("SELECT project_id FROM mash.project_identifiers WHERE group_id=$1 AND kind=$2 AND node_id=$3 AND value=$4")
        .bind(group).bind(kind.name()).bind(node).bind(value)
        .fetch_optional(connection).await.map_err(database)
}

/// Assign a chat just written. A subagent's chat takes its parent's project
/// when the parent is retained; chat-scoped records follow their chat.
pub(in crate::history) async fn chat(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<(), AppError> {
    let parent: Option<(Option<String>,)> = sqlx::query_as("SELECT p.project_id FROM mash.chats c JOIN mash.chats p ON p.group_id=c.group_id AND p.node_id=c.node_id AND p.id=c.parent_chat_id WHERE c.group_id=$1 AND c.node_id=$2 AND c.id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id)
        .fetch_optional(&mut *connection).await.map_err(database)?;
    let project = if let Some((project,)) = parent {
        project
    } else {
        let facts: Option<Facts> = sqlx::query_as("SELECT node_id,project,repository,checkout_root,checkout_main FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3")
            .bind(&identity.group_id).bind(&identity.node_id).bind(id)
            .fetch_optional(&mut *connection).await.map_err(database)?;
        let Some(facts) = facts else {
            return Ok(());
        };
        resolve(connection, &identity.group_id, &facts.sighting()).await?
    };
    sqlx::query("UPDATE mash.chats SET project_id=$4 WHERE group_id=$1 AND node_id=$2 AND (id=$3 OR parent_chat_id=$3) AND project_id IS DISTINCT FROM $4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(&project)
        .execute(&mut *connection).await.map_err(database)?;
    let scope = records::encode(&records::Scope::Chat { id: id.to_owned() })?;
    sqlx::query("UPDATE mash.records SET project_id=$4 WHERE group_id=$1 AND node_id=$2 AND scope=$3 AND NOT forgotten AND project_id IS DISTINCT FROM $4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(scope).bind(&project)
        .execute(connection).await.map_err(database)?;
    Ok(())
}

/// The project of a record's scope, saved on the caller's machine: a
/// repository's or a folder's project, its chat's, or none for the person's.
pub(in crate::history) async fn scope(
    connection: &mut PgConnection,
    identity: &Identity,
    scope: &records::Scope,
) -> Result<Option<String>, AppError> {
    if let records::Scope::Chat { id } = scope {
        let project: Option<Option<String>> = sqlx::query_scalar(
            "SELECT project_id FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(id)
        .fetch_optional(connection)
        .await
        .map_err(database)?;
        return Ok(project.flatten());
    }
    let Some(key) = Key::of_scope(scope, &identity.node_id) else {
        return Ok(None);
    };
    let sighting = match key.kind {
        Kind::Repository => Sighting {
            address: Some(key.value),
            ..Sighting::default()
        },
        Kind::Folder => Sighting {
            node: key.node,
            folder: Some(key.value),
            ..Sighting::default()
        },
    };
    resolve(connection, &identity.group_id, &sighting).await
}

/// The project a read's scope names, without attaching anything: none for a
/// scope no project is known by.
pub(in crate::history) async fn known(
    connection: &mut PgConnection,
    identity: &Identity,
    scope: &records::Scope,
) -> Result<Option<String>, AppError> {
    let Some(key) = Key::of_scope(scope, &identity.node_id) else {
        return Ok(None);
    };
    held(
        connection,
        &identity.group_id,
        key.kind,
        &key.node,
        &key.value,
    )
    .await
}

/// Assign a machine's records that have no project yet, as after an archive
/// restored them. The caller holds the machine.
pub(in crate::history) async fn records(
    connection: &mut PgConnection,
    identity: &Identity,
) -> Result<(), AppError> {
    let scopes: Vec<String> = sqlx::query_scalar("SELECT DISTINCT scope FROM mash.records WHERE group_id=$1 AND node_id=$2 AND project_id IS NULL AND NOT forgotten")
        .bind(&identity.group_id).bind(&identity.node_id).fetch_all(&mut *connection).await.map_err(database)?;
    for text in scopes {
        let Ok(decoded) = records::decode::<records::Scope>(&text) else {
            continue;
        };
        if let Some(project) = scope(connection, identity, &decoded).await? {
            sqlx::query("UPDATE mash.records SET project_id=$4 WHERE group_id=$1 AND node_id=$2 AND scope=$3 AND NOT forgotten AND project_id IS NULL")
                .bind(&identity.group_id).bind(&identity.node_id).bind(&text).bind(project)
                .execute(&mut *connection).await.map_err(database)?;
        }
    }
    Ok(())
}
