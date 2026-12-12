//! A client says where it is: the checkout it runs in. The rules see it like
//! a chat that ran there, so a renamed repository resolves before any chat
//! under its new address is indexed.
use super::{HistoryStore, assign, database, reference, state};
use crate::projects::{Key, Observed, Place, rules::Sighting};
use crate::{AppError, records, shared::server::Identity};
use mash_model::project;

impl HistoryStore {
    pub async fn observe_place(
        &self,
        identity: &Identity,
        place: &Place,
        policy: crate::redaction::Policy,
    ) -> Result<Observed, AppError> {
        records::bounded_text(&place.folder, 4096, "folder")?;
        if place.remotes.len() > 8 {
            return Err(AppError::usage("a place names at most eight other remotes"));
        }
        for text in place.origin.iter().chain(&place.remotes) {
            records::bounded_text(text, 2048, "repository address")?;
        }
        let folder = place.main_folder.as_deref().unwrap_or(&place.folder);
        let Some(folder) = project::folder(folder) else {
            return Err(AppError::usage("a place's folder is an absolute path"));
        };
        let sighting = Sighting {
            node: identity.node_id.clone(),
            address: place.origin.as_deref().and_then(project::address),
            folder: Some(folder),
            remotes: place
                .remotes
                .iter()
                .filter_map(|remote| project::address(remote))
                .collect(),
            observed: true,
        };
        let mut transaction = self.write(identity).await?;
        let group = &identity.group_id;
        let Some(id) = assign::resolve(&mut transaction, group, &sighting).await? else {
            transaction.commit().await.map_err(database)?;
            return Ok(Observed::default());
        };
        let registry = state::load(&mut transaction, group).await?;
        let here = sighting.address.as_deref();
        let also = registry
            .addresses(&id)
            .filter(|address| Some(*address) != here)
            .map(|address| policy.text(address))
            .collect();
        let suggestions = registry
            .suggestions()
            .into_iter()
            .filter(|(first, second, _)| {
                [first, second]
                    .iter()
                    .any(|key: &&&Key| registry.project_of(key) == Some(id.as_str()))
            })
            .count();
        let project = reference(&mut transaction, group, &id).await?;
        transaction.commit().await.map_err(database)?;
        Ok(Observed {
            project,
            also,
            suggestions,
        })
    }
}
