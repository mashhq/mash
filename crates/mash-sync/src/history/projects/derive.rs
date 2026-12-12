//! Every chat's and record's project, derived again for a whole group: once
//! for rows stored before projects existed, again when the rules' version
//! rises, and after each of the person's decisions. Identifiers already
//! attached stay; only what no rule has seen yet is decided.
use super::assign::Facts;
use super::{HistoryStore, database, new_id, state};
use crate::projects::{Colour, Key, Kind, rules::Registry, rules::Sighting};
use crate::{AppError, records};
use mash_model::project::RULES;
use sqlx::PgConnection;

impl HistoryStore {
    /// Derive the projects of every group whose rows were last assigned by
    /// earlier rules, or never. Run once when the service starts.
    pub async fn derive_projects(&self) -> Result<(), AppError> {
        let groups: Vec<String> = sqlx::query_scalar("SELECT DISTINCT m.group_id FROM mash.machines m WHERE NOT EXISTS(SELECT 1 FROM mash.project_state s WHERE s.group_id=m.group_id AND s.derived_version>=$1) ORDER BY 1")
            .bind(RULES).fetch_all(&self.pool).await.map_err(database)?;
        for group in groups {
            let mut transaction = self.write_group(&group).await?;
            let before = state::load(&mut transaction, &group).await?;
            let mut after = before.clone();
            group_pass(&mut transaction, &group, &before, &mut after).await?;
            transaction.commit().await.map_err(database)?;
        }
        Ok(())
    }
}

/// Store `after`, see every stored chat and record scope that names
/// something new, and assign every chat and record. The caller holds the
/// group. Returns the group's revision, raised when anything changed.
pub(super) async fn group_pass(
    connection: &mut PgConnection,
    group: &str,
    before: &Registry,
    after: &mut Registry,
) -> Result<i64, AppError> {
    let now = crate::history::records::now()?;
    let first: bool = sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM mash.project_state WHERE group_id=$1 AND derived_version>0)")
        .bind(group).fetch_one(&mut *connection).await.map_err(database)?;
    // Oldest first, so an address a folder had earlier is known when a
    // later one arrives.
    let facts: Vec<Facts> = sqlx::query_as("SELECT node_id,project,repository,checkout_root,checkout_main FROM mash.chats WHERE group_id=$1 GROUP BY 1,2,3,4,5 ORDER BY min(coalesce(created_at,updated_at,0)),1,2,3,4,5")
        .bind(group).fetch_all(&mut *connection).await.map_err(database)?;
    let scopes: Vec<(String, String)> = sqlx::query_as("SELECT DISTINCT node_id,scope FROM mash.records WHERE group_id=$1 AND NOT forgotten ORDER BY 1,2")
        .bind(group).fetch_all(&mut *connection).await.map_err(database)?;
    let mut failed = None;
    let mut id = || {
        new_id().unwrap_or_else(|error| {
            failed = Some(error);
            String::new()
        })
    };
    let mut chats = Assigned::default();
    for fact in &facts {
        let project = after.see(&fact.sighting(), &mut id);
        chats.nodes.push(fact.node_id.clone());
        chats.folders.push(fact.project.clone());
        chats.repositories.push(fact.repository.clone());
        chats.roots.push(fact.checkout_root.clone());
        chats.mains.push(fact.checkout_main.clone());
        chats.projects.push(project);
    }
    let (mut nodes, mut texts, mut projects) = (Vec::new(), Vec::new(), Vec::new());
    for (node, text) in scopes {
        let Ok(scope) = records::decode::<records::Scope>(&text) else {
            continue;
        };
        let project = match Key::of_scope(&scope, &node) {
            Some(key) if key.kind == Kind::Repository => after.see(
                &Sighting {
                    address: Some(key.value),
                    ..Sighting::default()
                },
                &mut id,
            ),
            Some(key) => after.project_of(&key).map(str::to_owned),
            // Chat-scoped records follow their chat below.
            None => continue,
        };
        nodes.push(node);
        texts.push(text);
        projects.push(project);
    }
    if let Some(error) = failed {
        return Err(error);
    }
    let mut changed = state::save(connection, group, before, after, now).await?;
    changed |= sqlx::query("UPDATE mash.chats c SET project_id=m.project_id FROM unnest($2::text[],$3::bytea[],$4::bytea[],$5::bytea[],$6::bytea[],$7::text[]) AS m(node_id,project,repository,root,main,project_id) WHERE c.group_id=$1 AND c.node_id=m.node_id AND c.project IS NOT DISTINCT FROM m.project AND c.repository IS NOT DISTINCT FROM m.repository AND c.checkout_root IS NOT DISTINCT FROM m.root AND c.checkout_main IS NOT DISTINCT FROM m.main AND c.project_id IS DISTINCT FROM m.project_id AND NOT EXISTS(SELECT 1 FROM mash.chats p WHERE p.group_id=c.group_id AND p.node_id=c.node_id AND p.id=c.parent_chat_id)")
        .bind(group).bind(&chats.nodes).bind(&chats.folders).bind(&chats.repositories)
        .bind(&chats.roots).bind(&chats.mains).bind(&chats.projects)
        .execute(&mut *connection).await.map_err(database)?.rows_affected() > 0;
    // A subagent's chat takes its parent's project, however deep.
    for _ in 0..8 {
        let moved = sqlx::query("UPDATE mash.chats c SET project_id=p.project_id FROM mash.chats p WHERE c.group_id=$1 AND p.group_id=c.group_id AND p.node_id=c.node_id AND p.id=c.parent_chat_id AND c.project_id IS DISTINCT FROM p.project_id")
            .bind(group).execute(&mut *connection).await.map_err(database)?.rows_affected();
        if moved == 0 {
            break;
        }
        changed = true;
    }
    changed |= sqlx::query("UPDATE mash.records r SET project_id=m.project_id FROM unnest($2::text[],$3::text[],$4::text[]) AS m(node_id,scope,project_id) WHERE r.group_id=$1 AND r.node_id=m.node_id AND r.scope=m.scope AND NOT r.forgotten AND r.project_id IS DISTINCT FROM m.project_id")
        .bind(group).bind(&nodes).bind(&texts).bind(&projects)
        .execute(&mut *connection).await.map_err(database)?.rows_affected() > 0;
    changed |= sqlx::query("UPDATE mash.records r SET project_id=c.project_id FROM mash.chats c WHERE r.group_id=$1 AND NOT r.forgotten AND r.scope LIKE '{_kind_:_chat_%' AND c.group_id=r.group_id AND c.node_id=r.node_id AND c.id=(r.scope::jsonb->>'id') AND r.project_id IS DISTINCT FROM c.project_id")
        .bind(group).execute(&mut *connection).await.map_err(database)?.rows_affected() > 0;
    if first {
        changed |= colours(connection, group, now).await?;
    }
    sqlx::query("INSERT INTO mash.project_state(group_id,derived_version) VALUES($1,$2) ON CONFLICT (group_id) DO UPDATE SET derived_version=excluded.derived_version")
        .bind(group).bind(RULES).execute(&mut *connection).await.map_err(database)?;
    if changed {
        state::bump(connection, group).await
    } else {
        state::revision(connection, group).await
    }
}

/// The distinct facts of a group's chats, as columns, with each one's project.
#[derive(Default)]
struct Assigned {
    nodes: Vec<String>,
    folders: Vec<Option<Vec<u8>>>,
    repositories: Vec<Option<Vec<u8>>>,
    roots: Vec<Option<Vec<u8>>>,
    mains: Vec<Option<Vec<u8>>>,
    projects: Vec<Option<String>>,
}

/// The first time a group is derived, its six most active projects each get
/// a colour the person has not chosen; the rest stay neutral.
async fn colours(connection: &mut PgConnection, group: &str, now: i64) -> Result<bool, AppError> {
    let active: Vec<String> = sqlx::query_scalar("SELECT p.id FROM mash.projects p WHERE p.group_id=$1 AND p.merged_into IS NULL AND p.colour IS NULL AND p.style_source='detected' ORDER BY (SELECT count(*) FROM mash.chats c WHERE c.group_id=p.group_id AND c.project_id=p.id) DESC,p.created_at,p.id LIMIT $2")
        .bind(group).bind(i64::try_from(Colour::DEFAULTS.len()).unwrap_or(6))
        .fetch_all(&mut *connection).await.map_err(database)?;
    for (project, colour) in active.iter().zip(Colour::DEFAULTS) {
        sqlx::query("UPDATE mash.projects SET colour=$3,updated_at=$4 WHERE group_id=$1 AND id=$2")
            .bind(group)
            .bind(project)
            .bind(colour.name())
            .bind(now)
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    Ok(!active.is_empty())
}
