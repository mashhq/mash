//! Forgetting a chat or a record also forgets what only it told Mash about
//! projects: the identifiers the rules attached from it, the evidence and
//! "not this project" answers naming them, and a project left with nothing
//! that the person never touched. What the person attached stays until they
//! detach it.
use super::assign::Facts;
use super::{database, lock, state};
use crate::projects::{Key, Kind, Source};
use crate::{AppError, records, shared::server::Identity};
use sqlx::PgConnection;
use std::collections::BTreeSet;

/// What a chat about to be forgotten names. Read before its row is deleted.
pub(in crate::history) async fn of_chat(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<Vec<Key>, AppError> {
    let facts: Option<Facts> = sqlx::query_as("SELECT node_id,project,repository,checkout_root,checkout_main FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id)
        .fetch_optional(connection).await.map_err(database)?;
    Ok(facts.map_or_default(|facts| keys(&facts)))
}

fn keys(facts: &Facts) -> Vec<Key> {
    let sighting = facts.sighting();
    let address = sighting.address.map(|value| Key {
        kind: Kind::Repository,
        node: String::new(),
        value,
    });
    let folder = sighting.folder.map(|value| Key {
        kind: Kind::Folder,
        node: sighting.node,
        value,
    });
    address.into_iter().chain(folder).collect()
}

/// Remove the detected identifiers among `named` that no retained chat or
/// record still names, with everything that rested on them. Call after the
/// forgotten rows are gone, in the same transaction.
pub(in crate::history) async fn prune(
    connection: &mut PgConnection,
    identity: &Identity,
    named: &[Key],
) -> Result<(), AppError> {
    if named.is_empty() {
        return Ok(());
    }
    let group = &identity.group_id;
    lock(connection, group).await?;
    let before = state::load(connection, group).await?;
    let candidates: Vec<&Key> = named
        .iter()
        .filter(|key| {
            before
                .identifiers
                .get(*key)
                .is_some_and(|held| held.source == Source::Detected)
        })
        .collect();
    if candidates.is_empty() {
        return Ok(());
    }
    let mut supported: BTreeSet<Key> = BTreeSet::new();
    let facts: Vec<Facts> = sqlx::query_as("SELECT DISTINCT node_id,project,repository,checkout_root,checkout_main FROM mash.chats WHERE group_id=$1")
        .bind(group).fetch_all(&mut *connection).await.map_err(database)?;
    for fact in &facts {
        supported.extend(keys(fact));
    }
    let scopes: Vec<(String, String)> = sqlx::query_as(
        "SELECT DISTINCT node_id,scope FROM mash.records WHERE group_id=$1 AND NOT forgotten",
    )
    .bind(group)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    for (node, scope) in scopes {
        if let Ok(scope) = records::decode::<records::Scope>(&scope) {
            supported.extend(Key::of_scope(&scope, &node));
        }
    }
    let mut after = before.clone();
    for key in candidates {
        if supported.contains(key) {
            continue;
        }
        after.identifiers.remove(key);
        // A decision that named it keeps its place in the order, not the
        // address or folder.
        sqlx::query("UPDATE mash.project_decisions SET detail=replace(detail::text,to_jsonb($2::text)::text,'\"\"')::jsonb WHERE group_id=$1 AND position(to_jsonb($2::text)::text IN detail::text)>0")
            .bind(group).bind(&key.value).execute(&mut *connection).await.map_err(database)?;
        after.exclusions.retain(|(excluded, _)| excluded != key);
        after
            .evidence
            .retain(|(first, second, _)| first != key && second != key);
    }
    let now = crate::history::records::now()?;
    if !state::save(connection, group, &before, &after, now).await? {
        return Ok(());
    }
    // A project the rules made, that now is known by nothing, holds nothing
    // and that no decision names, goes with them.
    sqlx::query("DELETE FROM mash.projects p WHERE p.group_id=$1 AND p.name_source='detected' AND p.style_source='detected' AND p.merged_into IS NULL AND NOT EXISTS(SELECT 1 FROM mash.project_identifiers i WHERE i.group_id=p.group_id AND i.project_id=p.id) AND NOT EXISTS(SELECT 1 FROM mash.chats c WHERE c.group_id=p.group_id AND c.project_id=p.id) AND NOT EXISTS(SELECT 1 FROM mash.records r WHERE r.group_id=p.group_id AND r.project_id=p.id) AND NOT EXISTS(SELECT 1 FROM mash.project_decisions d WHERE d.group_id=p.group_id AND d.project_id=p.id) AND NOT EXISTS(SELECT 1 FROM mash.projects m WHERE m.group_id=p.group_id AND m.merged_into=p.id)")
        .bind(group).execute(&mut *connection).await.map_err(database)?;
    state::bump(connection, group).await?;
    Ok(())
}
