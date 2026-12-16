use super::{Identity, Store};
use crate::{
    AppError,
    records::{Get, List, Page, Record},
};

impl Store {
    pub async fn record_capture(
        &self,
        identity: &Identity,
        policy: crate::records::capture::Policy,
        input: crate::records::capture::Request,
    ) -> Result<crate::records::capture::Response, AppError> {
        self.history.record_capture(identity, &policy, &input).await
    }

    pub async fn record_matches(
        &self,
        identity: &Identity,
        input: crate::records::matches::Request,
    ) -> Result<crate::records::matches::Response, AppError> {
        self.history
            .record_matches(identity, &input, self.responses)
            .await
    }

    pub async fn extraction_checkpoint(
        &self,
        identity: &Identity,
        input: crate::records::extraction::Inspect,
    ) -> Result<crate::records::extraction::State, AppError> {
        self.history.extraction_checkpoint(identity, &input).await
    }

    pub async fn extract_records(
        &self,
        identity: &Identity,
        input: crate::records::extraction::Request,
    ) -> Result<crate::records::extraction::Result, AppError> {
        let result = self.history.extract_records(identity, &input).await?;
        let revision = self
            .history
            .head(identity)
            .await?
            .map_or(0, |head| head.revision);
        self.events.announce_all(identity, revision, true);
        Ok(result)
    }

    pub async fn recall_records(
        &self,
        identity: &Identity,
        input: crate::records::recall::Request,
    ) -> Result<crate::records::recall::Response, AppError> {
        self.history
            .recall_records(identity, &input, self.responses)
            .await
    }

    /// The queue, masked for the reader like every record answer.
    pub async fn record_queue(
        &self,
        identity: &Identity,
        input: crate::records::queue::Request,
    ) -> Result<crate::records::queue::Response, AppError> {
        let mut queue = self.history.record_queue(identity, &input).await?;
        let entries = queue.items.iter_mut().flat_map(|item| &mut item.records);
        for entry in entries {
            entry.record.redact(self.responses);
        }
        Ok(queue)
    }

    pub async fn mutate_record(
        &self,
        identity: &Identity,
        input: crate::records::Mutation,
    ) -> Result<crate::records::Receipt, AppError> {
        let result = self.history.mutate_record(identity, &input).await?;
        if let crate::records::Change::Review { node_id, .. } = &input.change {
            self.announce_review(identity, node_id.as_deref()).await?;
            return Ok(result);
        }
        let revision = self
            .history
            .head(identity)
            .await?
            .map_or(0, |head| head.revision);
        self.events.announce_all(identity, revision, true);
        Ok(result)
    }

    /// The person's decision about a record on any machine of the group.
    /// Both the reviewer's and the owner's listeners hear of it.
    pub async fn review_record(
        &self,
        identity: &Identity,
        input: crate::records::review::Request,
    ) -> Result<crate::records::Receipt, AppError> {
        let result = self.history.review_record(identity, &input).await?;
        self.announce_review(identity, input.record.node_id.as_deref())
            .await?;
        Ok(result)
    }

    async fn announce_review(
        &self,
        identity: &Identity,
        owner: Option<&str>,
    ) -> Result<(), AppError> {
        let owner = Identity {
            node_id: owner.unwrap_or(&identity.node_id).to_owned(),
            ..identity.clone()
        };
        let revision = self
            .history
            .head(&owner)
            .await?
            .map_or(0, |head| head.revision);
        self.events.announce_all(&owner, revision, true);
        Ok(())
    }

    pub async fn list_records(&self, identity: &Identity, input: List) -> Result<Page, AppError> {
        self.history.list_records(identity, &input).await
    }

    pub async fn get_record(&self, identity: &Identity, input: Get) -> Result<Record, AppError> {
        let scope = Identity {
            node_id: input
                .node_id
                .clone()
                .unwrap_or_else(|| identity.node_id.clone()),
            ..identity.clone()
        };
        self.history.get_record(&scope, &input).await
    }
}
