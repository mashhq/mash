//! Projects in the history database: the group's identifiers and the
//! person's decisions, and the `project_id` the service derives for every
//! chat and record from them. What a client uploaded is never rewritten.
//!
//! Every writer here holds at least its own machine row
//! (`HistoryStore::write`); a decision holds every machine row of the group,
//! taken in `node_id` order. Creating a project or an identifier also takes
//! the group's advisory lock, always after the machine rows, so two machines
//! that see a new address at once create one project.
use super::{HistoryStore, database};
use crate::{AppError, projects, shared::server::Identity};
use sqlx::{PgConnection, Postgres, Transaction};

pub(super) mod assign;
mod change;
mod derive;
pub(super) mod forget;
mod listing;
mod observe;
pub(super) mod state;
#[cfg(test)]
mod tests;

pub(super) use listing::reference;

/// Serialize creation of projects and identifiers within one group, for the
/// rest of the transaction.
pub(super) async fn lock(connection: &mut PgConnection, group: &str) -> Result<(), AppError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('mash.projects:'||$1,0))")
        .bind(group)
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

impl HistoryStore {
    /// A transaction that holds every machine row of the group and its
    /// project lock: no chat or record of the group is written beside it.
    pub(super) async fn write_group(
        &self,
        group: &str,
    ) -> Result<Transaction<'_, Postgres>, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        sqlx::query(
            "SELECT node_id FROM mash.machines WHERE group_id=$1 ORDER BY node_id FOR UPDATE",
        )
        .bind(group)
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        lock(&mut transaction, group).await?;
        Ok(transaction)
    }

    /// The group's project revision: it rises with every change to a
    /// project, an identifier or what belongs to a project.
    pub async fn project_revision(&self, identity: &Identity) -> Result<i64, AppError> {
        state::revision(
            &mut *self.pool.acquire().await.map_err(database)?,
            &identity.group_id,
        )
        .await
    }
}

/// The project a read's scope names.
pub(super) struct Scoped {
    pub(super) reference: projects::Reference,
    /// Whether records saved under a folder are recalled on other machines:
    /// only in a project known by folders alone. Where a repository address
    /// names the project, a record saved under a path is that machine's.
    pub(super) folders_travel: bool,
}

/// The project a read's scope names, attaching nothing: none for a scope no
/// project is known by.
pub(super) async fn of_scope(
    connection: &mut PgConnection,
    identity: &Identity,
    scope: &crate::records::Scope,
) -> Result<Option<Scoped>, AppError> {
    let Some(id) = assign::known(connection, identity, scope).await? else {
        return Ok(None);
    };
    let addressed: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.project_identifiers WHERE group_id=$1 AND project_id=$2 AND kind='repository')")
        .bind(&identity.group_id).bind(&id).fetch_one(&mut *connection).await.map_err(database)?;
    Ok(reference(connection, &identity.group_id, &id)
        .await?
        .map(|reference| Scoped {
            reference,
            folders_travel: !addressed,
        }))
}

/// The live project an ID names, following merges; the ID itself when no
/// project has it, which then matches nothing.
pub(super) async fn live(
    connection: &mut PgConnection,
    group: &str,
    id: &str,
) -> Result<String, AppError> {
    let mut current = id.to_owned();
    for _ in 0..16 {
        let next: Option<Option<String>> =
            sqlx::query_scalar("SELECT merged_into FROM mash.projects WHERE group_id=$1 AND id=$2")
                .bind(group)
                .bind(&current)
                .fetch_optional(&mut *connection)
                .await
                .map_err(database)?;
        match next.flatten() {
            Some(next) => current = next,
            None => break,
        }
    }
    Ok(current)
}

/// A new opaque project ID.
fn new_id() -> Result<String, AppError> {
    Ok(format!("prj_{}", &super::token()?[..20]))
}

fn masked(value: &str) -> String {
    crate::redaction::Policy::ON.text(value)
}

fn kind(name: &str) -> Result<projects::Kind, AppError> {
    projects::Kind::parse(name)
        .ok_or_else(|| AppError::database_data("invalid project identifier kind"))
}
