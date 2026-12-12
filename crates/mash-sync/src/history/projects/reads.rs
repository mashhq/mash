//! A read's scope as the stored scopes it covers: every address and folder
//! its project is known by, each a scope some record was saved under.
use super::{aliases, database, described};
use crate::projects::{Aliases, Key, Kind, Reference};
use crate::{AppError, records, shared::server::Identity};
use sqlx::PgConnection;
use std::collections::HashMap;

/// What a scope covers.
pub(in crate::history) struct Scoped {
    /// The project the scope belongs to, when it names an address or a
    /// folder that has one.
    pub(in crate::history) project: Option<Reference>,
    /// Stored scopes that name no machine: the person's, or repository
    /// addresses. Read from every machine of the group unless the caller
    /// asks for its own.
    pub(in crate::history) shared: Vec<String>,
    /// Stored scopes that name the caller's machine: its folders and chats.
    pub(in crate::history) local: Vec<String>,
}

/// The stored scopes a requested scope covers. A repository or a folder
/// that belongs to a project covers every address of the project and the
/// caller's own folders in it; anything else covers itself, as before
/// projects.
pub(in crate::history) async fn scoped(
    connection: &mut PgConnection,
    identity: &Identity,
    scope: &records::Scope,
) -> Result<Scoped, AppError> {
    let own = records::encode(scope)?;
    let machine = matches!(
        scope,
        records::Scope::LocalProject { .. } | records::Scope::Chat { .. }
    );
    let mut found = Scoped {
        project: None,
        shared: Vec::new(),
        local: Vec::new(),
    };
    if machine {
        found.local.push(own.clone());
    } else {
        found.shared.push(own.clone());
    }
    let Some(key) = Key::of_scope(scope, &identity.node_id) else {
        return Ok(found);
    };
    let group = &identity.group_id;
    let aliases = aliases(connection, group).await?;
    let Some(project) = aliases.project_of(&key) else {
        return Ok(found);
    };
    // Scopes are stored as they were sent, in any spelling, so each is read
    // and keyed here rather than compared in SQL.
    let stored: Vec<(String, String)> = sqlx::query_as("SELECT DISTINCT node_id,scope FROM mash.records WHERE group_id=$1 AND NOT forgotten AND (scope LIKE '{_kind_:_repository_%' OR (scope LIKE '{_kind_:_local_project_%' AND node_id=$2))")
        .bind(group).bind(&identity.node_id).fetch_all(&mut *connection).await.map_err(database)?;
    for (node, text) in stored {
        let Ok(decoded) = records::decode::<records::Scope>(&text) else {
            continue;
        };
        let Some(other) = Key::of_scope(&decoded, &node) else {
            continue;
        };
        if text == own || aliases.project_of(&other).as_deref() != Some(project.as_str()) {
            continue;
        }
        match other.kind {
            Kind::Repository => found.shared.push(text),
            Kind::Folder => found.local.push(text),
        }
    }
    found.project = Some(reference(connection, group, &project).await?);
    Ok(found)
}

async fn reference(
    connection: &mut PgConnection,
    group: &str,
    project: &str,
) -> Result<Reference, AppError> {
    Ok(described(connection, group)
        .await?
        .remove(project)
        .unwrap_or_else(|| Reference::unnamed(project)))
}

/// Name each record's project beside its scope, which stays what the record
/// was saved under.
pub(in crate::history) async fn stamp(
    connection: &mut PgConnection,
    group: &str,
    found: &mut [&mut records::Record],
) -> Result<(), AppError> {
    if found.is_empty() {
        return Ok(());
    }
    let aliases = aliases(connection, group).await?;
    let described = described(connection, group).await?;
    for record in found {
        record.project = of_record(&aliases, &described, record);
    }
    Ok(())
}

fn of_record(
    aliases: &Aliases,
    described: &HashMap<String, Reference>,
    record: &records::Record,
) -> Option<Reference> {
    let key = Key::of_scope(&record.scope, record.node_id.as_deref()?)?;
    let project = aliases.project_of(&key)?;
    Some(
        described
            .get(&project)
            .cloned()
            .unwrap_or_else(|| Reference::unnamed(&project)),
    )
}

/// The project an address or folder belongs to, as answers show it.
pub(super) async fn of_key(
    connection: &mut PgConnection,
    group: &str,
    key: &Key,
) -> Result<Option<Reference>, AppError> {
    let aliases = aliases(connection, group).await?;
    match aliases.project_of(key) {
        Some(project) => Ok(Some(reference(connection, group, &project).await?)),
        None => Ok(None),
    }
}
