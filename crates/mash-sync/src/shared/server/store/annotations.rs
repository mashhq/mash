//! The store's side of annotation: a chat's chapters as the service finds
//! them, one chapter's dialogue as its note reads it (masked under the
//! service's policy, the person's lines first within one budget), keeping a
//! chapter's note and the chat's annotation after checking them again, and
//! reading a chat's annotation and notes back, masked like every other read.
use super::{Identity, Store};
use crate::AppError;
use crate::history::{Boundaries, KeptAnnotation, KeptNote, PlanRow, StoredNote};
use crate::shared::protocol::annotations::{
    Annotator, CHAPTER_BUDGET, ChapterNote, ChatAnnotation, ChatRef, ChatRequest, Claim, Correct,
    Corrected, Fact, ItemKind, Line, NoteItem, Speaker, State, collapse, select,
};
use crate::shared::protocol::chapters::{Chapter, Chapters, outline_digest};

mod checks;
pub use checks::{check_chain, check_note, check_summary, summary_text};

/// A chat as a run finds it: the machine that holds it, its fingerprint
/// and its chapters.
pub struct Found {
    pub scope: Identity,
    pub fingerprint: String,
    pub chapters: Vec<Chapter>,
    /// The chat is too short to have chapters, and is read as one: it is
    /// noted whole, and has no chapters to name.
    pub whole: bool,
}

/// One chapter as its note reads it.
pub struct PreparedChapter {
    /// The lines chosen, and how many were left out.
    pub section: crate::shared::protocol::annotations::Section,
    /// Every line of the chapter's dialogue, masked, for checking citations.
    pub dialogue: Vec<Line>,
}

impl PreparedChapter {
    /// The dialogue the citations are checked against.
    pub fn lines(&self) -> crate::shared::protocol::annotations::Dialogue<'_> {
        crate::shared::protocol::annotations::Dialogue::new(
            self.dialogue
                .iter()
                .map(|line| (line.message_id.as_str(), line.by, line.text.as_str())),
        )
    }
}

/// What to keep for one chat: its facts, written over `notes`, or why it
/// failed or was excluded.
pub struct Keep<'a> {
    pub found: &'a Found,
    pub chat: &'a str,
    pub annotator: Annotator,
    pub annotator_version: u32,
    pub model: &'a str,
    pub prompt_digest: &'a str,
    pub run_id: Option<&'a str>,
    pub notes: &'a [ChapterNote],
    pub outcome: Result<&'a [Fact], (State, &'a str)>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

/// One chapter's note to keep.
pub struct KeepNote<'a> {
    pub found: &'a Found,
    pub chat: &'a str,
    pub chapter: &'a Chapter,
    pub prepared: Option<&'a PreparedChapter>,
    pub version: u32,
    pub model: &'a str,
    pub prompt_digest: &'a str,
    pub run_id: Option<&'a str>,
    pub outcome: Result<&'a [NoteItem], &'a str>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

impl Store {
    pub(super) fn member(&self, identity: &Identity, node: &str) -> Result<Identity, AppError> {
        crate::shared::validation::valid_id(node)?;
        if !self
            .nodes(&identity.group_id)
            .iter()
            .any(|known| known == node)
        {
            return Err(AppError::not_found(format!(
                "machine {node:?} is not in this group"
            )));
        }
        Ok(Identity {
            node_id: node.to_owned(),
            ..identity.clone()
        })
    }

    /// What a run over `chats` of the caller's group would read.
    pub async fn annotation_plan(
        &self,
        identity: &Identity,
        chats: &[ChatRef],
        annotator: Annotator,
        version: u32,
        model: &str,
    ) -> Result<Vec<PlanRow>, AppError> {
        for chat in chats {
            self.member(identity, &chat.node_id)?;
        }
        self.history
            .annotation_plan(&identity.group_id, chats, annotator, version, model)
            .await
    }

    /// A chat's chapters as the service finds them now, or nothing when the
    /// chat is gone.
    pub async fn annotation_chapters(
        &self,
        identity: &Identity,
        chat: &ChatRef,
    ) -> Result<Option<Found>, AppError> {
        self.member(identity, &chat.node_id)?;
        let request = Chapters {
            node_id: chat.node_id.clone(),
            chat_id: chat.chat_id.clone(),
        };
        match self.found_chapters(identity, &request).await {
            Ok((scope, fingerprint, found)) if found.chapters.is_empty() => {
                let Some((message_id, first_ordinal, last_ordinal, messages)) =
                    self.history.chat_span(&scope, &chat.chat_id).await?
                else {
                    return Ok(None);
                };
                Ok(Some(Found {
                    chapters: vec![Chapter {
                        message_id,
                        first_ordinal,
                        last_ordinal,
                        messages: u64::try_from(messages).unwrap_or(0),
                        turns: None,
                        started_at: None,
                        boundary: crate::shared::protocol::chapters::ChapterBoundary::Start,
                        opening: None,
                        title: None,
                        description: None,
                    }],
                    scope,
                    fingerprint,
                    whole: true,
                }))
            }
            Ok((scope, fingerprint, found)) => Ok(Some(Found {
                scope,
                fingerprint,
                chapters: found.chapters,
                whole: false,
            })),
            Err(error) if error.error.kind == crate::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The notes this version and model kept for a chat's chapters.
    pub async fn chapter_notes(
        &self,
        scope: &Identity,
        chat: &str,
        version: u32,
        model: &str,
    ) -> Result<Vec<StoredNote>, AppError> {
        self.history
            .chapter_notes(scope, chat, version, model)
            .await
    }

    /// One chapter's dialogue as its note reads it, or nothing when the chat
    /// changed since its chapters were found or went.
    pub async fn chapter_input(
        &self,
        found: &Found,
        chat: &str,
        chapter: &Chapter,
    ) -> Result<Option<PreparedChapter>, AppError> {
        let Some((fingerprint, rows)) = self
            .history
            .chapter_lines(
                &found.scope,
                chat,
                chapter.first_ordinal,
                chapter.last_ordinal,
            )
            .await?
        else {
            return Ok(None);
        };
        if fingerprint != found.fingerprint {
            return Ok(None);
        }
        let responses = self.responses;
        let dialogue: Vec<Line> = rows
            .into_iter()
            .filter_map(|row| {
                let by = match (row.role.as_str(), row.origin.as_str()) {
                    ("assistant", _) => Speaker::Agent,
                    ("user", "person") => Speaker::Person,
                    _ => Speaker::Prompt,
                };
                let text = collapse(&responses.text(&row.text));
                (!text.is_empty()).then_some(Line {
                    message_id: row.id,
                    ordinal: row.ordinal,
                    by,
                    text,
                })
            })
            .collect();
        let section = select(&dialogue, &[], CHAPTER_BUDGET)
            .into_iter()
            .next()
            .unwrap_or_default();
        Ok(Some(PreparedChapter { section, dialogue }))
    }

    /// Keep one chapter's note after checking its items again against the
    /// chapter's dialogue. False when the chat changed or went.
    pub async fn keep_chapter_note(&self, keep: KeepNote<'_>) -> Result<bool, AppError> {
        if let Ok(items) = keep.outcome {
            let lines = keep
                .prepared
                .map(PreparedChapter::lines)
                .ok_or_else(|| AppError::internal("a chapter note kept without its lines"))?;
            let problems = check_note(items, &lines);
            if !problems.is_empty() {
                return Err(AppError::usage(format!(
                    "invalid chapter note: {}",
                    problems.join(" ")
                )));
            }
        }
        self.history
            .keep_chapter_note(
                &keep.found.scope,
                KeptNote {
                    chat: keep.chat,
                    chapter: Boundaries {
                        message_id: &keep.chapter.message_id,
                        last_ordinal: keep.chapter.last_ordinal,
                        messages: i64::try_from(keep.chapter.messages).unwrap_or(i64::MAX),
                    },
                    fingerprint: &keep.found.fingerprint,
                    annotator_version: keep.version,
                    model: keep.model,
                    prompt_digest: keep.prompt_digest,
                    run_id: keep.run_id,
                    outcome: keep.outcome,
                    input_tokens: keep.input_tokens,
                    output_tokens: keep.output_tokens,
                },
            )
            .await
    }

    /// Keep one chat's annotation after checking its facts again against
    /// the notes they were written over. False when the chat changed or went.
    pub async fn keep_annotation(&self, keep: Keep<'_>) -> Result<bool, AppError> {
        if let Ok(facts) = keep.outcome {
            let problems = check_chain(facts, keep.notes);
            if !problems.is_empty() {
                return Err(AppError::usage(format!(
                    "invalid annotation: {}",
                    problems.join(" ")
                )));
            }
        }
        self.history
            .keep_annotation(
                &keep.found.scope,
                KeptAnnotation {
                    chat: keep.chat,
                    annotator: keep.annotator,
                    annotator_version: keep.annotator_version,
                    model: keep.model,
                    fingerprint: &keep.found.fingerprint,
                    prompt_digest: keep.prompt_digest,
                    run_id: keep.run_id,
                    outcome: keep.outcome,
                    input_tokens: keep.input_tokens,
                    output_tokens: keep.output_tokens,
                },
            )
            .await
    }

    /// Correct a chat's annotation as the person decided, and answer with
    /// it as it now stands, masked like every read.
    pub async fn correct_annotation(
        &self,
        identity: &Identity,
        input: &Correct,
    ) -> Result<Corrected, AppError> {
        if input.chat_id.is_empty() || input.chat_id.len() > 4096 {
            return Err(AppError::usage("invalid annotation correction"));
        }
        let scope = self.member(identity, &input.node_id)?;
        let revision = self.history.correct_annotation(&scope, input).await?;
        let chat = self
            .chat_annotation(
                identity,
                &ChatRequest {
                    node_id: input.node_id.clone(),
                    chat_id: input.chat_id.clone(),
                },
            )
            .await?;
        Ok(Corrected {
            operation_id: input.operation_id.clone(),
            revision,
            chat,
        })
    }

    /// A chat's latest annotation, and the notes of its chapters as they
    /// stand now by the same version and model, masked under the service's
    /// policy.
    pub async fn chat_annotation(
        &self,
        identity: &Identity,
        input: &ChatRequest,
    ) -> Result<ChatAnnotation, AppError> {
        let scope = self.member(identity, &input.node_id)?;
        let mut annotation = self
            .history
            .chat_annotation(&scope, &input.chat_id, Annotator::ChatFacets)
            .await?;
        let responses = self.responses;
        let mut chapters = Vec::new();
        let mut summary = Vec::new();
        if let Some(annotation) = &mut annotation {
            annotation.reason = annotation
                .reason
                .as_deref()
                .map(|text| responses.text(text));
            for fact in &mut annotation.facts {
                fact.statement = responses.text(&fact.statement);
                fact.quote = responses.text(&fact.quote);
                if let Claim::Choice { subject, .. } | Claim::Topic { phrase: subject } =
                    &mut fact.claim
                {
                    *subject = responses.text(subject);
                }
            }
            let outline;
            (chapters, outline) = self
                .current_notes(
                    identity,
                    input,
                    annotation.annotator_version,
                    &annotation.model,
                )
                .await?;
            // The summary's sentences, while the chapters it was written for
            // stand.
            let stored = self.history.chapter_names(&scope, &input.chat_id).await?;
            if stored
                .summary
                .is_some_and(|(written_for, _)| Some(written_for) == outline)
            {
                summary = stored.sentences;
            }
        }
        for sentence in &mut summary {
            sentence.statement = responses.text(&sentence.statement);
        }
        for note in &mut chapters {
            for item in &mut note.items {
                item.statement = responses.text(&item.statement);
                item.quote = responses.text(&item.quote);
                if let ItemKind::Choice { subject, .. } = &mut item.kind {
                    *subject = responses.text(subject);
                }
            }
        }
        // The topics of a current annotation; its phrases as kept, since a
        // stale or failed one's may no longer be the chat's.
        let mut topics = Vec::new();
        if annotation
            .as_ref()
            .is_some_and(|annotation| annotation.state == State::Current)
        {
            topics = self
                .history
                .chat_topics(&scope.group_id, &input.node_id, &input.chat_id)
                .await?;
        }
        for topic in &mut topics {
            topic.phrase = responses.text(&topic.phrase);
            for step in &mut topic.path {
                step.title = step.title.as_deref().map(|title| responses.text(title));
            }
        }
        Ok(ChatAnnotation {
            chat_id: input.chat_id.clone(),
            annotation,
            chapters,
            summary,
            topics,
        })
    }

    /// The notes kept for the chapters the chat has now, in order, and the
    /// digest of those chapters (none for a chat read whole).
    async fn current_notes(
        &self,
        identity: &Identity,
        input: &ChatRequest,
        version: u32,
        model: &str,
    ) -> Result<(Vec<ChapterNote>, Option<String>), AppError> {
        let chat = ChatRef {
            node_id: input.node_id.clone(),
            chat_id: input.chat_id.clone(),
        };
        let Some(found) = self.annotation_chapters(identity, &chat).await? else {
            return Ok((Vec::new(), None));
        };
        let stored = self
            .chapter_notes(&found.scope, &input.chat_id, version, model)
            .await?;
        let outline = (!found.whole).then(|| outline_digest(&found.chapters));
        let notes = current(&found.chapters, stored)
            .into_iter()
            .filter_map(|note| note.and_then(Result::ok))
            .collect();
        Ok((notes, outline))
    }
}

/// For each chapter, in order, its stored note when one was written for
/// exactly its boundaries: passed (`Ok`) or failed with why (`Err`).
pub fn current(
    chapters: &[Chapter],
    stored: Vec<StoredNote>,
) -> Vec<Option<Result<ChapterNote, String>>> {
    let mut stored: std::collections::HashMap<String, StoredNote> = stored
        .into_iter()
        .map(|note| (note.note.message_id.clone(), note))
        .collect();
    chapters
        .iter()
        .map(|chapter| {
            stored
                .remove(&chapter.message_id)
                .filter(|note| {
                    note.note.last_ordinal == chapter.last_ordinal
                        && u64::try_from(note.note.messages).ok() == Some(chapter.messages)
                })
                .map(|note| match note.failed {
                    None => Ok(note.note),
                    Some(reason) => Err(reason),
                })
        })
        .collect()
}
