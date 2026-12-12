//! The person's decisions, from any machine of the group: one transaction
//! that holds the whole group, changes its identifiers, assigns every chat
//! and record again and keeps what moved.
use super::{HistoryStore, database, derive, new_id, reference, state};
use crate::projects::{Change, Changed, Identifier, changes::Moved};
use crate::{AppError, shared::server::Identity};
use sqlx::types::Json;

impl HistoryStore {
    pub async fn change_project(
        &self,
        identity: &Identity,
        change: &Change,
    ) -> Result<Changed, AppError> {
        let group = &identity.group_id;
        let mut transaction = self.write_group(group).await?;
        let before = state::load(&mut transaction, group).await?;
        let mut after = before.clone();
        // What the merge of this project moved, for its exact inverse.
        let merged: Vec<Moved> = match change {
            Change::Restore { project } => {
                let detail: Option<Json<serde_json::Value>> = sqlx::query_scalar("SELECT detail FROM mash.project_decisions WHERE group_id=$1 AND action='merge' AND project_id=$2 ORDER BY sequence DESC LIMIT 1")
                    .bind(group).bind(project).fetch_optional(&mut *transaction).await.map_err(database)?;
                detail
                    .and_then(|detail| serde_json::from_value(detail.0["moved"].clone()).ok())
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        };
        let mut failed = None;
        let outcome = after.decide(
            change,
            &mut || {
                new_id().unwrap_or_else(|error| {
                    failed = Some(error);
                    String::new()
                })
            },
            &|_| merged.clone(),
        )?;
        if let Some(error) = failed {
            return Err(error);
        }
        let changed = before != after;
        let revision = derive::group_pass(&mut transaction, group, &before, &mut after).await?;
        if changed {
            // A merge is kept under the project that went away, which is
            // what `restore` names.
            let subject = match change {
                Change::Merge { from, .. } => Some(before.resolve(from)?),
                _ => outcome.project.clone(),
            };
            // Identifiers are kept as keys, the form forgetting looks for.
            let named: Vec<Identifier> = change
                .identifiers()
                .into_iter()
                .filter_map(|identifier| identifier.key().ok())
                .map(|key| Identifier::from(&key))
                .collect();
            let detail = serde_json::json!({
                "moved": outcome.moved,
                "identifiers": named,
                "change": change.identifiers().is_empty().then_some(change),
            });
            sqlx::query("INSERT INTO mash.project_decisions(group_id,decided_at,node_id,action,project_id,detail) VALUES($1,$2,$3,$4,$5,$6)")
                .bind(group).bind(crate::history::records::now()?).bind(&identity.node_id)
                .bind(change.name()).bind(subject).bind(Json(detail))
                .execute(&mut *transaction).await.map_err(database)?;
        }
        let project = match &outcome.project {
            Some(id) => reference(&mut transaction, group, id).await?,
            None => None,
        };
        transaction.commit().await.map_err(database)?;
        Ok(Changed {
            project,
            changed,
            revision,
        })
    }
}
