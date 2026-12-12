//! What Mashy reads of a chat to summarize it: for each chapter, the first
//! lines of its dialogue (its opening request among them), and for a long
//! chapter two lines from its middle, the person's first, and its last two,
//! read through the same masked chat pages the transcript shows. Tool calls,
//! tool output and harness text are left out, every line is cut short, and
//! nothing else of the chat is read.
use crate::assistant::lookups::{clip, said};
use crate::{AppError, Dash};
use mash_app::core::{self, Operation};
use mash_app::shared::protocol::chapters::{Chapter, ChatChapters};

/// Messages read from a chapter's start.
const HEAD_MESSAGES: u32 = 24;
/// Dialogue lines kept from a chapter's start.
const HEAD_LINES: usize = 5;
/// Messages read at a long chapter's middle and before its end, and the
/// dialogue lines kept from each.
const SAMPLE_MESSAGES: u32 = 12;
const SAMPLE_LINES: usize = 2;
/// Characters of one line.
const LINE: usize = 320;

/// One line of dialogue: who said it and what, on one line.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(super) struct Line {
    pub(super) by: &'static str,
    pub(super) text: String,
}

/// What Mashy reads of one chapter.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub(super) struct Excerpt {
    pub(super) start: Vec<Line>,
    /// Lines from its middle, the person's first, when it is long.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) middle: Vec<Line>,
    /// The last lines, when the chapter goes on past its start.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) end: Vec<Line>,
}

/// Chapters read at once.
const READING: usize = 4;

/// Each chapter's excerpt, in order.
pub(super) async fn read(
    state: &Dash,
    chat: &str,
    node: Option<String>,
    found: &ChatChapters,
) -> Result<Vec<Excerpt>, AppError> {
    let mut excerpts = Vec::with_capacity(found.chapters.len());
    for group in found.chapters.chunks(READING) {
        let reads = group
            .iter()
            .map(|chapter| excerpt(state, chat, node.clone(), chapter));
        excerpts.extend(futures_util::future::try_join_all(reads).await?);
    }
    Ok(excerpts)
}

async fn excerpt(
    state: &Dash,
    chat: &str,
    node: Option<String>,
    chapter: &Chapter,
) -> Result<Excerpt, AppError> {
    let first = u32::try_from(chapter.first_ordinal).unwrap_or(0);
    let last = u32::try_from(chapter.last_ordinal).unwrap_or(first);
    let head = page(state, chat, node.clone(), first, HEAD_MESSAGES).await?;
    let start: Vec<Line> = lines(&head, chapter).into_iter().take(HEAD_LINES).collect();
    let read_to = first.saturating_add(HEAD_MESSAGES);
    let mut excerpt = Excerpt {
        start,
        ..Excerpt::default()
    };
    if last < read_to {
        return Ok(excerpt);
    }
    let from = last.saturating_sub(SAMPLE_MESSAGES - 1).max(read_to);
    let tail = lines(
        &page(state, chat, node.clone(), from, SAMPLE_MESSAGES).await?,
        chapter,
    );
    excerpt.end = tail[tail.len().saturating_sub(SAMPLE_LINES)..].to_vec();
    // A long chapter's start and end can miss what it was mostly about.
    let middle = first + (last - first) / 2;
    if middle >= read_to && middle.saturating_add(SAMPLE_MESSAGES) < from {
        let mut found = lines(
            &page(state, chat, node, middle, SAMPLE_MESSAGES).await?,
            chapter,
        );
        found.sort_by_key(|line| line.by != "reader");
        found.truncate(SAMPLE_LINES);
        excerpt.middle = found;
    }
    Ok(excerpt)
}

/// The dialogue among `messages` that belongs to `chapter`.
fn lines(messages: &[mash_app::storage::Message], chapter: &Chapter) -> Vec<Line> {
    messages
        .iter()
        .filter(|message| {
            message.ordinal >= chapter.first_ordinal && message.ordinal <= chapter.last_ordinal
        })
        .filter_map(said)
        .map(|(by, text)| Line {
            by,
            text: clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), LINE),
        })
        .collect()
}

async fn page(
    state: &Dash,
    chat: &str,
    node: Option<String>,
    offset: u32,
    limit: u32,
) -> Result<Vec<mash_app::storage::Message>, AppError> {
    match core::execute(core::Request {
        paths: state.paths.clone(),
        operation: Operation::ChatMessages {
            chat_id: chat.to_owned(),
            offset,
            limit,
            node,
        },
    })
    .await?
    {
        core::Response::View(view) => Ok(view.messages),
        _ => Err(AppError::internal("unexpected chat page")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mash_app::shared::protocol::chapters::ChapterBoundary;

    fn message(ordinal: i64, role: &str, content: &str) -> mash_app::storage::Message {
        serde_json::from_value(serde_json::json!({
            "id": format!("m{ordinal}"), "ordinal": ordinal, "role": role,
            "content": content, "created_at": null
        }))
        .unwrap()
    }

    #[test]
    fn only_the_chapters_dialogue_is_read_one_short_line_each() {
        let chapter = Chapter {
            message_id: "m1".into(),
            first_ordinal: 1,
            last_ordinal: 3,
            messages: 3,
            turns: Some(1),
            started_at: None,
            boundary: ChapterBoundary::Shift,
            opening: None,
            title: None,
            description: None,
        };
        let long = "word ".repeat(200);
        let found = lines(
            &[
                message(0, "user", "before the chapter"),
                message(1, "user", "add cargo\ndeny please"),
                message(2, "assistant", "[Thinking] private"),
                message(3, "assistant", &long),
                message(4, "user", "after the chapter"),
            ],
            &chapter,
        );
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(
            found[0],
            Line {
                by: "reader",
                text: "add cargo deny please".into()
            }
        );
        assert_eq!(found[1].by, "agent");
        assert_eq!(found[1].text.chars().count(), LINE + 1);
    }
}
