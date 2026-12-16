//! One chat of a run, through both passes: a note for each chapter that has
//! none for its boundaries (each kept as soon as it passes, so a stopped
//! run's notes are used by the next), then the chat's annotation over the
//! notes, and the chat's summary and chapter titles when every chapter has
//! a note. A request that failed is never sent again.
use super::Shared;
use super::writer::{self, chapter, chat::ChatWritten, ending};
use mash_app::model::{Failed, Failure};
use mash_app::shared::protocol::annotations::{Annotator, ChapterNote, ChatRef, Fact, Line, State};
use mash_app::shared::protocol::chapters::{ChapterName, ChapterNames};
use mash_app::shared::server::store::{
    FoundChat, KeepAnnotation, KeepNote, current_notes, summary_text,
};

/// What one chat came to.
pub(crate) enum Done {
    /// Its annotation was kept: current, or excluded.
    Kept(State),
    /// The chat changed or went while it was read, or the run stopped
    /// admitting work before it finished: nothing more was kept.
    Skipped,
    /// It failed for a reason of its own; the run goes on.
    Failed(String),
    /// The model service refused in a way every request would: the run stops.
    Stop(String),
}

/// What a failed request means for the run. One not sent for the run's
/// limits leaves the chat as it was: the run stops through its meter.
fn failed(failed: &Failed) -> Done {
    let said = failed.error.error.message.clone();
    if failed.failure == Failure::Limit {
        Done::Skipped
    } else if failed.failure.stops_work() {
        Done::Stop(said)
    } else {
        Done::Failed(said)
    }
}

fn local(error: &crate::AppError) -> Done {
    Done::Failed(error.error.message.clone())
}

/// Record a chat left out without a request.
pub(crate) async fn exclude(
    shared: &Shared,
    chat: &ChatRef,
    reason: &str,
) -> Result<Done, crate::AppError> {
    let Some(found) = shared
        .app
        .store
        .annotation_chapters(&shared.identity, chat)
        .await?
    else {
        return Ok(Done::Skipped);
    };
    keep(
        shared,
        &found,
        chat,
        (&[], &[]),
        Err((State::Excluded, reason)),
        (None, None),
    )
    .await
}

/// Keep what a chat came to: its facts with the notes and ending lines they
/// were written over, or why it failed or was excluded.
async fn keep(
    shared: &Shared,
    found: &FoundChat,
    chat: &ChatRef,
    (notes, ending): (&[ChapterNote], &[Line]),
    outcome: Result<&[Fact], (State, &str)>,
    tokens: (Option<u64>, Option<u64>),
) -> Result<Done, crate::AppError> {
    let state = match outcome {
        Ok(_) => State::Current,
        Err((state, _)) => state,
    };
    let kept = shared
        .app
        .store
        .keep_annotation(KeepAnnotation {
            found,
            chat: &chat.chat_id,
            annotator: Annotator::ChatFacets,
            annotator_version: writer::VERSION,
            model: &shared.service.config.model,
            prompt_digest: &shared.prompt,
            run_id: Some(&shared.active.id),
            notes,
            ending,
            outcome,
            input_tokens: tokens.0,
            output_tokens: tokens.1,
        })
        .await?;
    Ok(match (kept, outcome) {
        (false, _) => Done::Skipped,
        (true, Err((State::Failed, reason))) => Done::Failed(reason.to_owned()),
        (true, _) => Done::Kept(state),
    })
}

/// Send one chat through both passes.
pub(crate) async fn annotate(shared: &Shared, chat: &ChatRef) -> Done {
    let found = match shared
        .app
        .store
        .annotation_chapters(&shared.identity, chat)
        .await
    {
        Ok(Some(found)) => found,
        Ok(None) => return Done::Skipped,
        Err(error) => return local(&error),
    };
    let chapters = match notes(shared, &found, chat).await {
        Ok(chapters) => chapters,
        Err(Done::Failed(reason)) => {
            // The chat fails with its chapter, so the next estimate shows it
            // as failed before; the notes that passed are kept for then.
            let failed = keep(
                shared,
                &found,
                chat,
                (&[], &[]),
                Err((State::Failed, &reason)),
                (None, None),
            )
            .await;
            return failed.unwrap_or(Done::Failed(reason));
        }
        Err(done) => return done,
    };
    let noted: Vec<(usize, &ChapterNote)> = chapters
        .iter()
        .enumerate()
        .filter_map(|(index, note)| note.as_ref().map(|note| (index + 1, note)))
        .collect();
    let result = if noted.is_empty() {
        keep(
            shared,
            &found,
            chat,
            (&[], &[]),
            Err((State::Excluded, "The chat has no dialogue to annotate.")),
            (None, None),
        )
        .await
    } else if !shared.sending() {
        return Done::Skipped;
    } else {
        whole(shared, &found, chat, &noted).await
    };
    result.unwrap_or_else(|error| local(&error))
}

/// The note of every chapter, written where there is none for its
/// boundaries; `None` for a chapter with no dialogue. A chapter whose note
/// failed fails the chat, after its note is kept with why.
async fn notes(
    shared: &Shared,
    found: &FoundChat,
    chat: &ChatRef,
) -> Result<Vec<Option<ChapterNote>>, Done> {
    let config = &shared.service.config;
    let stored = shared
        .app
        .store
        .chapter_notes(&found.scope, &chat.chat_id, writer::VERSION, &config.model)
        .await
        .map_err(|error| local(&error))?;
    let current = current_notes(&found.chapters, stored);
    let mut notes = Vec::with_capacity(found.chapters.len());
    for (chapter, note) in found.chapters.iter().zip(current) {
        if let Some(Ok(note)) = note {
            notes.push(Some(note));
            continue;
        }
        if !shared.sending() {
            return Err(Done::Skipped);
        }
        let prepared = match shared
            .app
            .store
            .chapter_input(found, &chat.chat_id, chapter)
            .await
        {
            Ok(Some(prepared)) => prepared,
            Ok(None) => return Err(Done::Skipped),
            Err(error) => return Err(local(&error)),
        };
        if prepared.dialogue.is_empty() {
            notes.push(None);
            continue;
        }
        let written = chapter::note(&shared.to(), &prepared).await;
        shared.count();
        let written = match written {
            Ok(written) => written,
            Err(request) => {
                let done = failed(&request);
                if let Done::Failed(reason) = &done {
                    // Kept with why, so the next estimate shows it.
                    let _ = keep_note(
                        shared,
                        found,
                        chat,
                        chapter,
                        &prepared,
                        Err(reason.as_str()),
                        (None, None),
                    )
                    .await;
                }
                return Err(done);
            }
        };
        let outcome = written.outcome.as_deref().map_err(String::as_str);
        let kept = keep_note(
            shared,
            found,
            chat,
            chapter,
            &prepared,
            outcome,
            (written.input_tokens, written.output_tokens),
        )
        .await;
        match (kept, written.outcome) {
            (Err(error), _) => return Err(local(&error)),
            (Ok(false), _) => return Err(Done::Skipped),
            (Ok(true), Err(reason)) => {
                return Err(Done::Failed(format!("A chapter's note failed: {reason}")));
            }
            (Ok(true), Ok(items)) => {
                shared.record(|run| run.chapters_done += 1);
                notes.push(Some(ChapterNote {
                    message_id: chapter.message_id.clone(),
                    last_ordinal: chapter.last_ordinal,
                    messages: i64::try_from(chapter.messages).unwrap_or(i64::MAX),
                    items,
                }));
            }
        }
    }
    Ok(notes)
}

async fn keep_note(
    shared: &Shared,
    found: &FoundChat,
    chat: &ChatRef,
    chapter: &mash_app::shared::protocol::chapters::Chapter,
    prepared: &mash_app::shared::server::store::PreparedChapter,
    outcome: Result<&[mash_app::shared::protocol::annotations::NoteItem], &str>,
    tokens: (Option<u64>, Option<u64>),
) -> Result<bool, crate::AppError> {
    shared
        .app
        .store
        .keep_chapter_note(KeepNote {
            found,
            chat: &chat.chat_id,
            chapter,
            prepared: Some(prepared),
            version: writer::VERSION,
            model: &shared.service.config.model,
            prompt_digest: &shared.prompt,
            run_id: Some(&shared.active.id),
            outcome,
            input_tokens: tokens.0,
            output_tokens: tokens.1,
        })
        .await
}

/// The chat's ending: its last lines of dialogue, read from its last
/// chapters until they hold enough; `None` when the chat changed or went.
async fn last_lines(
    shared: &Shared,
    found: &FoundChat,
    chat: &ChatRef,
) -> Result<Option<Vec<Line>>, crate::AppError> {
    let mut tail: Vec<Line> = Vec::new();
    for chapter in found.chapters.iter().rev().take(ending::CHAPTERS) {
        let Some(prepared) = shared
            .app
            .store
            .chapter_input(found, &chat.chat_id, chapter)
            .await?
        else {
            return Ok(None);
        };
        let mut lines = prepared.dialogue;
        lines.append(&mut tail);
        tail = lines;
        if ending::enough(&tail) {
            break;
        }
    }
    Ok(Some(ending::lines(&tail)))
}

/// The chat pass over its notes and ending, and what it writes.
async fn whole(
    shared: &Shared,
    found: &FoundChat,
    chat: &ChatRef,
    noted: &[(usize, &ChapterNote)],
) -> Result<Done, crate::AppError> {
    let Some(last) = last_lines(shared, found, chat).await? else {
        return Ok(Done::Skipped);
    };
    let written = writer::chat::annotate(&shared.to(), noted, &last).await;
    shared.count();
    let written = match written {
        Ok(written) => written,
        Err(request) => {
            let done = failed(&request);
            if let Done::Failed(reason) = &done {
                keep(
                    shared,
                    found,
                    chat,
                    (&[], &[]),
                    Err((State::Failed, reason)),
                    (None, None),
                )
                .await?;
            }
            return Ok(done);
        }
    };
    let used = (written.input_tokens, written.output_tokens);
    let written_over: Vec<ChapterNote> = noted.iter().map(|(_, note)| (*note).clone()).collect();
    let ChatWritten {
        facts,
        summary,
        mut titles,
    } = match written.outcome {
        Ok(written) => written,
        Err(reason) => {
            return keep(
                shared,
                found,
                chat,
                (&written_over, &last),
                Err((State::Failed, &reason)),
                used,
            )
            .await;
        }
    };
    let done = keep(
        shared,
        found,
        chat,
        (&written_over, &last),
        Ok(&facts),
        used,
    )
    .await?;
    // Titles and the summary, for a chat whose every chapter has a note:
    // a chapter is never named without one, and a chat read whole has none.
    if matches!(done, Done::Kept(_)) && !found.whole && noted.len() == found.chapters.len() {
        titles.sort_by_key(|(n, _, _)| *n);
        let names = found
            .chapters
            .iter()
            .zip(titles)
            .map(|(chapter, (_, title, description))| ChapterName {
                message_id: chapter.message_id.clone(),
                last_ordinal: chapter.last_ordinal,
                messages: chapter.messages,
                title,
                description,
            })
            .collect();
        if let Err(error) = shared
            .app
            .store
            .keep_annotated_names(
                &shared.identity,
                ChapterNames {
                    node_id: chat.node_id.clone(),
                    chat_id: chat.chat_id.clone(),
                    summary: summary_text(&summary),
                    chapters: names,
                },
                &summary,
                &written_over,
            )
            .await
        {
            tracing::warn!(error = %error.error.message, "a chat's chapter titles were not kept");
        }
    }
    Ok(done)
}
