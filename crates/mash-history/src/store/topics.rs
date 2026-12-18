//! A chat's topic phrases and the topics each falls under, as its notes
//! carry them, masked for the response.
use super::Store;
use crate::AppError;
use crate::shared::protocol::annotations::{Annotation, ChatRequest, State};
use crate::shared::protocol::topics::{ChatSubject, ChatTopic};

impl Store {
    /// The topics and subjects of a chat's current annotation; a stale or
    /// failed one's phrases may no longer be the chat's.
    pub(super) async fn grouped(
        &self,
        group: &str,
        input: &ChatRequest,
        annotation: Option<&Annotation>,
    ) -> Result<(Vec<ChatTopic>, Vec<ChatSubject>), AppError> {
        if annotation.is_none_or(|annotation| annotation.state != State::Current) {
            return Ok((self.chat_topics(group, input).await?, Vec::new()));
        }
        Ok((
            self.chat_topics(group, input).await?,
            self.chat_subjects(group, input).await?,
        ))
    }

    async fn chat_topics(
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

    async fn chat_subjects(
        &self,
        group: &str,
        input: &ChatRequest,
    ) -> Result<Vec<ChatSubject>, AppError> {
        let mut subjects = self
            .history
            .chat_subjects(group, &input.node_id, &input.chat_id)
            .await?;
        for subject in &mut subjects {
            subject.variant = self.responses.text(&subject.variant);
            subject.title = subject
                .title
                .as_deref()
                .map(|title| self.responses.text(title));
        }
        Ok(subjects)
    }
}
