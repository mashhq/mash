//! The group's projects as answers show them.
use super::{HistoryStore, database, kind, state};
use crate::projects::rules::Registry;
use crate::projects::{
    Attached, Colour, Identifier, Key, LIMIT, List, Listing, Project, Reference, Suggestion,
};
use crate::{AppError, shared::server::Identity};
use sqlx::PgConnection;
use std::collections::HashMap;

type Row = (String, String, Option<String>, Option<String>);

fn of((id, name, colour, icon): Row) -> Reference {
    Reference {
        id,
        name,
        colour: colour.as_deref().and_then(Colour::parse),
        icon,
    }
}

/// One project as it appears beside a chat or a record.
pub(in crate::history) async fn reference(
    connection: &mut PgConnection,
    group: &str,
    id: &str,
) -> Result<Option<Reference>, AppError> {
    let row: Option<Row> =
        sqlx::query_as("SELECT id,name,colour,icon FROM mash.projects WHERE group_id=$1 AND id=$2")
            .bind(group)
            .bind(id)
            .fetch_optional(connection)
            .await
            .map_err(database)?;
    Ok(row.map(of))
}

impl HistoryStore {
    /// The group's projects, most active first, and what to ask the person.
    pub async fn list_projects(
        &self,
        identity: &Identity,
        request: &List,
        policy: crate::redaction::Policy,
    ) -> Result<Listing, AppError> {
        let group = &identity.group_id;
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        let registry = state::load(&mut transaction, group).await?;
        let rows: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as("SELECT p.id,p.created_at,p.updated_at,(SELECT count(*) FROM mash.chats c WHERE c.group_id=p.group_id AND c.project_id=p.id),(SELECT count(*) FROM mash.records r WHERE r.group_id=p.group_id AND r.project_id=p.id AND NOT r.forgotten) FROM mash.projects p WHERE p.group_id=$1")
            .bind(group).fetch_all(&mut *transaction).await.map_err(database)?;
        let attached: Vec<(String, String, String, i64)> = sqlx::query_as(
            "SELECT kind,node_id,value,attached_at FROM mash.project_identifiers WHERE group_id=$1",
        )
        .bind(group)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database)?;
        let mut times = HashMap::new();
        for (name, node, value, at) in attached {
            times.insert(
                Key {
                    kind: kind(&name)?,
                    node,
                    value,
                },
                at,
            );
        }
        let seen: Vec<Seen> = sqlx::query_as(
            "SELECT kind,node_id,value,reason,seen_at FROM mash.project_evidence WHERE group_id=$1",
        )
        .bind(group)
        .fetch_all(&mut *transaction)
        .await
        .map_err(database)?;
        let revision = state::revision(&mut transaction, group).await?;
        transaction.commit().await.map_err(database)?;

        let shown = |key: &Key| match Identifier::from(key) {
            Identifier::Repository { address } => Identifier::Repository {
                address: policy.text(&address),
            },
            Identifier::Folder { node_id, path } => Identifier::Folder {
                node_id,
                path: policy.text(&path),
            },
        };
        let mut projects = Vec::new();
        for (id, created_at, updated_at, chats, records) in rows {
            let Some(meta) = registry.projects.get(&id) else {
                continue;
            };
            if meta.merged_into.is_some() && !request.include_merged {
                continue;
            }
            // Addresses before folders, as the key orders them.
            let identifiers = registry
                .identifiers
                .iter()
                .filter(|(_, held)| held.project == id)
                .map(|(key, held)| Attached {
                    identifier: shown(key),
                    source: held.source,
                    reason: held.reason,
                    attached_at: times.get(key).copied().unwrap_or(created_at),
                })
                .collect();
            projects.push(Project {
                id,
                name: meta.name.clone(),
                colour: meta.colour,
                icon: meta.icon.clone(),
                identifiers,
                chats: u64::try_from(chats).unwrap_or(0),
                records: u64::try_from(records).unwrap_or(0),
                created_at,
                updated_at,
                merged_into: meta.merged_into.clone(),
            });
        }
        projects.sort_by(|a, b| {
            (b.chats + b.records)
                .cmp(&(a.chats + a.records))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
        let truncated = projects.len() > LIMIT;
        projects.truncate(LIMIT);
        let suggestions = suggested(&registry, &seen, &shown);
        Ok(Listing {
            projects,
            suggestions,
            truncated,
            revision,
        })
    }
}

type Seen = (String, String, String, String, i64);

/// What to ask the person: each open pair with both sides' projects.
fn suggested(
    registry: &Registry,
    seen: &[Seen],
    shown: &dyn Fn(&Key) -> Identifier,
) -> Vec<Suggestion> {
    let named = |id: &str| {
        registry.projects.get(id).map(|meta| Reference {
            id: id.to_owned(),
            name: meta.name.clone(),
            colour: meta.colour,
            icon: meta.icon.clone(),
        })
    };
    let mut suggestions = Vec::new();
    for (first, second, reason) in registry.suggestions() {
        let project = registry.project_of(first).and_then(named);
        let other_project = registry.project_of(second).and_then(named);
        let (Some(project), Some(other_project)) = (project, other_project) else {
            continue;
        };
        let since = seen
            .iter()
            .filter(|(name, node, value, why, _)| {
                *name == first.kind.name()
                    && *node == first.node
                    && *value == first.value
                    && *why == reason.name()
            })
            .map(|found| found.4)
            .min()
            .unwrap_or(0);
        suggestions.push(Suggestion {
            reason,
            identifier: shown(first),
            project,
            other: shown(second),
            other_project,
            since,
        });
    }
    suggestions
}
