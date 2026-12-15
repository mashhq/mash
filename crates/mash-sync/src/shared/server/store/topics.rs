//! A chat's topic phrases and the topics each falls under, as its notes
//! carry them, masked for the response.
use super::Store;
use crate::AppError;
use crate::shared::protocol::annotations::ChatRequest;
use crate::shared::protocol::topics::ChatTopic;

impl Store {
    pub(super) async fn chat_topics(
        &self,
        group: &str,
        input: &ChatRequest,
    ) -> Result<Vec<ChatTopic>, AppError> {
        let mut topics = self
            .history
            .chat_topics(group, &input.node_id, &input.chat_id)
            .await?;
        for topic in &mut topics {
            topic.phrase = self.responses.text(&topic.phrase);
            for step in &mut topic.path {
                step.title = step
                    .title
                    .as_deref()
                    .map(|title| self.responses.text(title));
            }
        }
        Ok(topics)
    }
}
