use super::{Identity, Store};
use crate::{AppError, projects};

impl Store {
    /// The group's projects and what to ask the person, masked for the reader.
    pub async fn list_projects(
        &self,
        identity: &Identity,
        input: projects::List,
    ) -> Result<projects::Listing, AppError> {
        self.history
            .list_projects(identity, &input, self.responses)
            .await
    }

    /// See where a client is and answer with its project.
    pub async fn observe_place(
        &self,
        identity: &Identity,
        input: projects::Place,
    ) -> Result<projects::Observed, AppError> {
        self.history
            .observe_place(identity, &input, self.responses)
            .await
    }

    /// One of the person's decisions. It may move chats and records of every
    /// machine in the group, so every list rereads.
    pub async fn change_project(
        &self,
        identity: &Identity,
        input: projects::Change,
    ) -> Result<projects::Changed, AppError> {
        let result = self.history.change_project(identity, &input).await?;
        if result.changed {
            let revision = self
                .history
                .head(identity)
                .await?
                .map_or(0, |head| head.revision);
            self.events.announce_all(identity, revision, true);
        }
        Ok(result)
    }

    /// Preview or carry out a move of records to another scope.
    pub async fn move_records(
        &self,
        identity: &Identity,
        input: crate::records::moving::Request,
    ) -> Result<crate::records::moving::Response, AppError> {
        let mut result = self.history.move_records(identity, &input).await?;
        if result.moved {
            let revision = self
                .history
                .head(identity)
                .await?
                .map_or(0, |head| head.revision);
            self.events.announce_all(identity, revision, true);
        }
        result.to.redact(self.responses);
        for record in &mut result.records {
            record.scope.redact(self.responses);
        }
        Ok(result)
    }
}
