//! One group's projects in memory, read from and written back to the
//! database: the rules change a `Registry`, and `save` stores the difference.
use super::{database, kind, masked};
use crate::AppError;
use crate::projects::{
    Colour, Evidence, Key, Reason, Source,
    rules::{Held, Meta, Registry},
};
use sqlx::PgConnection;

type ProjectRow = (
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    Option<String>,
);
type IdentifierRow = (String, String, String, String, String, String);
type EvidenceRow = (String, String, String, String, String, String, String);

fn key(name: &str, node: String, value: String) -> Result<Key, AppError> {
    Ok(Key {
        kind: kind(name)?,
        node,
        value,
    })
}

pub(in crate::history) async fn load(
    connection: &mut PgConnection,
    group: &str,
) -> Result<Registry, AppError> {
    let mut registry = Registry::default();
    let projects: Vec<ProjectRow> =
        sqlx::query_as("SELECT id,name,name_source,colour,icon,style_source,merged_into FROM mash.projects WHERE group_id=$1")
            .bind(group).fetch_all(&mut *connection).await.map_err(database)?;
    for (id, name, name_source, colour, icon, style_source, merged_into) in projects {
        registry.projects.insert(
            id,
            Meta {
                name,
                named: name_source == "confirmed",
                colour: colour.as_deref().and_then(Colour::parse),
                icon,
                styled: style_source == "confirmed",
                merged_into,
            },
        );
    }
    let identifiers: Vec<IdentifierRow> = sqlx::query_as("SELECT kind,node_id,value,project_id,source,reason FROM mash.project_identifiers WHERE group_id=$1")
        .bind(group).fetch_all(&mut *connection).await.map_err(database)?;
    for (name, node, value, project, source, reason) in identifiers {
        registry.identifiers.insert(
            key(&name, node, value)?,
            Held {
                project,
                source: Source::parse(&source),
                reason: Reason::parse(&reason),
            },
        );
    }
    let exclusions: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT kind,node_id,value,project_id FROM mash.project_exclusions WHERE group_id=$1",
    )
    .bind(group)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    for (name, node, value, project) in exclusions {
        registry
            .exclusions
            .insert((key(&name, node, value)?, project));
    }
    let evidence: Vec<EvidenceRow> = sqlx::query_as("SELECT kind,node_id,value,other_kind,other_node_id,other_value,reason FROM mash.project_evidence WHERE group_id=$1")
        .bind(group).fetch_all(&mut *connection).await.map_err(database)?;
    for (name, node, value, other_name, other_node, other_value, reason) in evidence {
        registry.evidence.insert((
            key(&name, node, value)?,
            key(&other_name, other_node, other_value)?,
            Evidence::parse(&reason),
        ));
    }
    Ok(registry)
}

/// Store what changed between two states of a group's registry. Returns
/// whether anything did; the caller bumps the revision once for its whole
/// change.
pub(in crate::history) async fn save(
    connection: &mut PgConnection,
    group: &str,
    before: &Registry,
    after: &Registry,
    now: i64,
) -> Result<bool, AppError> {
    if before == after {
        return Ok(false);
    }
    // New projects first: identifiers and `merged_into` refer to them.
    for (id, meta) in &after.projects {
        if !before.projects.contains_key(id) {
            sqlx::query("INSERT INTO mash.projects(group_id,id,name,name_source,colour,icon,style_source,created_at,updated_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$8)")
                .bind(group).bind(id).bind(&meta.name).bind(source(meta.named))
                .bind(meta.colour.map(Colour::name)).bind(&meta.icon).bind(source(meta.styled)).bind(now)
                .execute(&mut *connection).await.map_err(database)?;
        }
    }
    for (id, meta) in &after.projects {
        if before
            .projects
            .get(id)
            .is_none_or(|earlier| earlier != meta)
        {
            sqlx::query("UPDATE mash.projects SET name=$3,name_source=$4,colour=$5,icon=$6,style_source=$7,merged_into=$8,updated_at=$9 WHERE group_id=$1 AND id=$2")
                .bind(group).bind(id).bind(&meta.name).bind(source(meta.named))
                .bind(meta.colour.map(Colour::name)).bind(&meta.icon).bind(source(meta.styled))
                .bind(&meta.merged_into).bind(now)
                .execute(&mut *connection).await.map_err(database)?;
        }
    }
    for key in before.identifiers.keys() {
        if !after.identifiers.contains_key(key) {
            sqlx::query("DELETE FROM mash.project_identifiers WHERE group_id=$1 AND kind=$2 AND node_id=$3 AND value=$4")
                .bind(group).bind(key.kind.name()).bind(&key.node).bind(&key.value)
                .execute(&mut *connection).await.map_err(database)?;
        }
    }
    for (key, held) in &after.identifiers {
        if before.identifiers.get(key) != Some(held) {
            sqlx::query("INSERT INTO mash.project_identifiers(group_id,kind,node_id,value,display_value,project_id,source,reason,attached_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT (group_id,kind,node_id,value) DO UPDATE SET project_id=excluded.project_id,source=excluded.source,reason=excluded.reason,attached_at=excluded.attached_at")
                .bind(group).bind(key.kind.name()).bind(&key.node).bind(&key.value).bind(masked(&key.value))
                .bind(&held.project).bind(held.source.name()).bind(held.reason.name()).bind(now)
                .execute(&mut *connection).await.map_err(database)?;
        }
    }
    for (key, project) in before.exclusions.difference(&after.exclusions) {
        sqlx::query("DELETE FROM mash.project_exclusions WHERE group_id=$1 AND kind=$2 AND node_id=$3 AND value=$4 AND project_id=$5")
            .bind(group).bind(key.kind.name()).bind(&key.node).bind(&key.value).bind(project)
            .execute(&mut *connection).await.map_err(database)?;
    }
    for (key, project) in after.exclusions.difference(&before.exclusions) {
        sqlx::query("INSERT INTO mash.project_exclusions(group_id,kind,node_id,value,project_id,decided_at) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING")
            .bind(group).bind(key.kind.name()).bind(&key.node).bind(&key.value).bind(project).bind(now)
            .execute(&mut *connection).await.map_err(database)?;
    }
    for (first, second, reason) in before.evidence.difference(&after.evidence) {
        sqlx::query("DELETE FROM mash.project_evidence WHERE group_id=$1 AND kind=$2 AND node_id=$3 AND value=$4 AND other_kind=$5 AND other_node_id=$6 AND other_value=$7 AND reason=$8")
            .bind(group).bind(first.kind.name()).bind(&first.node).bind(&first.value)
            .bind(second.kind.name()).bind(&second.node).bind(&second.value).bind(reason.name())
            .execute(&mut *connection).await.map_err(database)?;
    }
    for (first, second, reason) in after.evidence.difference(&before.evidence) {
        sqlx::query("INSERT INTO mash.project_evidence(group_id,kind,node_id,value,other_kind,other_node_id,other_value,reason,seen_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT DO NOTHING")
            .bind(group).bind(first.kind.name()).bind(&first.node).bind(&first.value)
            .bind(second.kind.name()).bind(&second.node).bind(&second.value).bind(reason.name()).bind(now)
            .execute(&mut *connection).await.map_err(database)?;
    }
    Ok(true)
}

const fn source(confirmed: bool) -> &'static str {
    if confirmed { "confirmed" } else { "detected" }
}

/// Raise the group's project revision and return it.
pub(in crate::history) async fn bump(
    connection: &mut PgConnection,
    group: &str,
) -> Result<i64, AppError> {
    sqlx::query_scalar("INSERT INTO mash.project_state(group_id,revision) VALUES($1,1) ON CONFLICT (group_id) DO UPDATE SET revision=mash.project_state.revision+1 RETURNING revision")
        .bind(group)
        .fetch_one(connection)
        .await
        .map_err(database)
}

pub(in crate::history) async fn revision(
    connection: &mut PgConnection,
    group: &str,
) -> Result<i64, AppError> {
    let revision: Option<i64> =
        sqlx::query_scalar("SELECT revision FROM mash.project_state WHERE group_id=$1")
            .bind(group)
            .fetch_optional(connection)
            .await
            .map_err(database)?;
    Ok(revision.unwrap_or(0))
}
