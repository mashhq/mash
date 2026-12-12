//! SQL's derived copy of Rust project resolution. Refreshes run after the
//! transaction's machine locks, under one group advisory lock. No machine
//! lock is acquired here: another machine may be waiting for this lock.
//! The next refresher sees the preceding commit before reading raw values.
use super::{aliases, database, described};
use crate::projects::{Key, Kind, chats::Resolver};
use crate::{AppError, records};
use sqlx::PgConnection;
use std::collections::{BTreeMap, BTreeSet};

/// Raise when address, folder, alias or display-name resolution changes.
pub(super) const VERSION: i32 = 1;

type Raw = (String, String, Vec<u8>);

/// Reconcile the distinct raw places, not individual chat memberships. The
/// table is private; only masked keys and names cross analytical views.
pub(in crate::history) async fn refresh(
    connection: &mut PgConnection,
    group: &str,
) -> Result<(), AppError> {
    lock(connection, group).await?;
    let mut raw: Vec<Raw> = sqlx::query_as(include_str!("lookup.sql"))
        .bind(group)
        .fetch_all(&mut *connection)
        .await
        .map_err(database)?;
    let scopes: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT node_id,scope FROM mash.records WHERE group_id=$1 AND NOT forgotten",
    )
    .bind(group)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    for (node, scope) in scopes {
        let scope: records::Scope = records::decode(&scope)?;
        match scope {
            records::Scope::Repository { identity } => {
                raw.push((node, "repository".into(), identity.into_bytes()));
            }
            records::Scope::LocalProject { path } => {
                raw.push((node, "folder".into(), path.into_bytes()));
            }
            records::Scope::Personal | records::Scope::Chat { .. } => {}
        }
    }
    let wanted = put(connection, group, raw).await?;
    let existing: Vec<Raw> =
        sqlx::query_as("SELECT node_id,kind,value FROM mash.project_lookup WHERE group_id=$1")
            .bind(group)
            .fetch_all(&mut *connection)
            .await
            .map_err(database)?;
    for (node, kind, value) in existing.into_iter().filter(|key| !wanted.contains(key)) {
        sqlx::query("DELETE FROM mash.project_lookup WHERE group_id=$1 AND node_id=$2 AND kind=$3 AND value=$4")
            .bind(group).bind(node).bind(kind).bind(value)
            .execute(&mut *connection).await.map_err(database)?;
    }
    Ok(())
}

pub(in crate::history) async fn lock(
    connection: &mut PgConnection,
    group: &str,
) -> Result<(), AppError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 352110))")
        .bind(group)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

/// The ordinary ingestion path reads only this chat's three raw places.
/// Existing values need no rewrite; alias changes use the full refresh.
pub(in crate::history) async fn chat(
    connection: &mut PgConnection,
    identity: &crate::shared::server::Identity,
    id: &str,
) -> Result<(), AppError> {
    lock(connection, &identity.group_id).await?;
    let raw: Vec<Raw> = sqlx::query_as("SELECT c.node_id,place.kind,place.value FROM mash.chats c CROSS JOIN LATERAL (VALUES ('repository',c.repository),('folder',c.main_project),('folder',c.project)) place(kind,value) WHERE c.group_id=$1 AND c.node_id=$2 AND c.id=$3 AND place.value IS NOT NULL AND NOT EXISTS(SELECT 1 FROM mash.project_lookup p WHERE p.group_id=c.group_id AND p.node_id=c.node_id AND p.kind=place.kind AND p.value_hash=sha256(place.value) AND p.version=$4)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).bind(VERSION)
        .fetch_all(&mut *connection).await.map_err(database)?;
    put(connection, &identity.group_id, raw).await?;
    Ok(())
}

async fn put(
    connection: &mut PgConnection,
    group: &str,
    raw: Vec<Raw>,
) -> Result<BTreeSet<Raw>, AppError> {
    if raw.is_empty() {
        return Ok(BTreeSet::new());
    }
    let resolver = Resolver::new(
        aliases(connection, group).await?,
        described(connection, group).await?,
    );
    let mut wanted = BTreeMap::new();
    for (node, kind, value) in raw {
        let text = std::str::from_utf8(&value)
            .map_err(|_| AppError::database_data("project value is not UTF-8"))?;
        let kind = super::kind(&kind)?;
        let key = match kind {
            Kind::Repository => Key::repository(text),
            Kind::Folder => Key::folder(&node, text),
        };
        // Invalid raw values do not hide a chat's next eligible fallback.
        if let Some(key) = key {
            let scope = match kind {
                Kind::Repository => records::Scope::Repository {
                    identity: text.into(),
                },
                Kind::Folder => records::Scope::LocalProject { path: text.into() },
            };
            wanted.insert(
                (node, kind.name().to_owned(), value),
                (resolver.reference(&key), records::encode(&scope)?),
            );
        }
    }
    for ((node, kind, value), (project, scope)) in &wanted {
        let policy = crate::redaction::Policy::ON;
        let key = crate::history::value::analytical(&policy.text(&project.key));
        let name = crate::history::value::analytical(&policy.text(&project.name));
        sqlx::query("INSERT INTO mash.project_lookup(group_id,node_id,kind,value,scope,project_key,project_name,version) VALUES($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT(group_id,node_id,kind,value_hash) DO UPDATE SET scope=excluded.scope,project_key=excluded.project_key,project_name=excluded.project_name,version=excluded.version WHERE (mash.project_lookup.scope,mash.project_lookup.project_key,mash.project_lookup.project_name,mash.project_lookup.version) IS DISTINCT FROM (excluded.scope,excluded.project_key,excluded.project_name,excluded.version)")
            .bind(group).bind(node).bind(kind).bind(value).bind(scope.as_bytes()).bind(key).bind(name).bind(VERSION)
            .execute(&mut *connection).await.map_err(database)?;
    }
    Ok(wanted.into_keys().collect())
}

/// A batch of usage events can introduce an empty recall's scope without
/// introducing a chat or record. Read only the batch that was just kept.
pub(in crate::history) async fn usage(
    connection: &mut PgConnection,
    group: &str,
    ids: &[i64],
) -> Result<(), AppError> {
    lock(connection, group).await?;
    let raw: Vec<Raw> = sqlx::query_as("SELECT DISTINCT node_id,CASE parameters #>> '{scope,kind}' WHEN 'repository' THEN 'repository' ELSE 'folder' END,convert_to(coalesce(parameters #>> '{scope,identity}',parameters #>> '{scope,path}'),'UTF8') FROM mash.usage_events WHERE group_id=$1 AND id=ANY($2) AND parameters #>> '{scope,kind}' IN ('repository','local_project') AND coalesce(parameters #>> '{scope,identity}',parameters #>> '{scope,path}') IS NOT NULL")
        .bind(group).bind(ids).fetch_all(&mut *connection).await.map_err(database)?;
    put(connection, group, raw).await?;
    Ok(())
}
