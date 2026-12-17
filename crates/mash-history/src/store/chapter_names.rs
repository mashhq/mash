//! The summary and chapter names an older dashboard sends for a chat after Mashy
//! wrote them. The service checks them again, as untrusted text, and keeps
//! them only for the chapters it finds now: a name goes with the boundaries
//! of its chapter and the summary with all of them, so they are served while
//! those chapters stand and never for a chat that has moved on. Forgetting
//! the chat deletes them.
use super::{Identity, Store, check_summary, summary_text};
use crate::AppError;
use crate::history::{KeptNames, StoredNames};
use crate::shared::protocol::annotations::{ChapterNote, SummarySentence};
use crate::shared::protocol::chapters::{
    ChapterNames, Chapters, ChatChapters, check_names, check_wording, outline_digest,
};

const CHANGED: &str = "The chat changed while Mashy wrote its summary, so nothing was kept. Press Summarize again to write it for the chat as it is now.";

impl Store {
    /// Keep a chat's summary and the names of every chapter it has now.
    pub async fn keep_chapter_names(
        &self,
        identity: &Identity,
        input: ChapterNames,
    ) -> Result<ChatChapters, AppError> {
        self.keep_names(identity, input, &[]).await
    }

    /// Keep the summary and names an annotator wrote over `notes`: each
    /// sentence of the summary rests on note items, checked like the
    /// annotation's other claims, and the summary is those sentences.
    pub async fn keep_annotated_names(
        &self,
        identity: &Identity,
        input: ChapterNames,
        sentences: &[SummarySentence],
        notes: &[ChapterNote],
    ) -> Result<ChatChapters, AppError> {
        let mut problems = check_summary(sentences, notes);
        if input.summary != summary_text(sentences) {
            problems.push("summary: it must be its sentences.".to_owned());
        }
        if !problems.is_empty() {
            return Err(AppError::usage(format!(
                "invalid summary: {}",
                problems.join(" ")
            )));
        }
        self.keep_names(identity, input, sentences).await
    }

    async fn keep_names(
        &self,
        identity: &Identity,
        input: ChapterNames,
        sentences: &[SummarySentence],
    ) -> Result<ChatChapters, AppError> {
        let request = Chapters {
            node_id: input.node_id.clone(),
            chat_id: input.chat_id.clone(),
        };
        let (scope, fingerprint, found) = self.found_chapters(identity, &request).await?;
        if found.chapters.is_empty() {
            return Err(AppError::usage("this chat has no chapters to name"));
        }
        let matches = found.chapters.len() == input.chapters.len()
            && found
                .chapters
                .iter()
                .zip(&input.chapters)
                .all(|(chapter, name)| name.names(chapter));
        if !matches {
            return Err(AppError::conflict(CHANGED));
        }
        let named =
            || {
                input.chapters.iter().enumerate().map(|(index, name)| {
                    (index + 1, name.title.as_str(), name.description.as_str())
                })
            };
        let mut problems = check_names(&input.summary, named());
        problems.extend(check_wording(&input.summary, named()));
        if !problems.is_empty() {
            return Err(AppError::usage(format!(
                "invalid chapter names: {}",
                problems.join(" ")
            )));
        }
        let kept = self
            .history
            .keep_chapter_names(
                &scope,
                &input.chat_id,
                KeptNames {
                    fingerprint: &fingerprint,
                    outline: &outline_digest(&found.chapters),
                    summary: &input.summary,
                    sentences,
                    names: &input.chapters,
                },
            )
            .await?;
        if !kept {
            return Err(AppError::conflict(CHANGED));
        }
        self.chapters(identity, request).await
    }
}

/// Put what is kept for a chat on the chapters it has now: each name on the
/// chapter it was written for, and the summary when every chapter is.
/// Everything is masked under the service's policy, like the openings.
pub(super) fn attach(
    found: &mut ChatChapters,
    stored: StoredNames,
    responses: crate::redaction::Policy,
) {
    let StoredNames { summary, names, .. } = stored;
    for chapter in &mut found.chapters {
        if let Some(name) = names.iter().find(|name| name.names(chapter)) {
            chapter.title = Some(responses.text(&name.title));
            chapter.description = Some(responses.text(&name.description));
        }
    }
    found.summary = summary
        .filter(|(outline, _)| {
            !found.chapters.is_empty() && *outline == outline_digest(&found.chapters)
        })
        .map(|(_, summary)| responses.text(&summary));
}
