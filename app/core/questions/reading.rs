//! What a model reads of chats themselves, a chapter at a time: its
//! dialogue, the person's lines first, read through the validated SQL path
//! within the scope, masked and cut to a fixed size; tool calls and their
//! output are never read. And what the relevance test is shown of a
//! chapter: its stored notes, or the person's own lines when it has none.
use super::answer::Item;
use super::lookups::{blank, text};
use super::run::Run;
use super::search::pool::Chapter;
use crate::AppError;
use crate::analytics::{ChatRef, QueryScope, ResultSet};
use std::collections::BTreeMap;

/// Messages of one chapter read.
const MESSAGES: u32 = 600;
/// Characters of one chapter sent to a model.
pub(super) const CHAPTER_BUDGET: usize = 8_000;
/// Characters of one line: the person's, and the agent's.
const PERSON_LINE: usize = 600;
const AGENT_LINE: usize = 300;

type Row = (bool, String, Option<String>, Option<String>, i64);

fn scope_of(run: &Run<'_>, chapter: &Chapter) -> QueryScope {
    QueryScope {
        chats: Some(vec![ChatRef {
            source_id: chapter.source_id.clone(),
            chat_id: chapter.chat_id.clone(),
        }]),
        turns: None,
        ..run.scope.clone()
    }
}

fn rows(result: &ResultSet) -> Vec<Row> {
    result
        .rows
        .iter()
        .filter_map(|row| {
            let person = text(result, row, "role")? == "user";
            let said = text(result, row, "dialogue_text")?;
            let most = if person { PERSON_LINE } else { AGENT_LINE };
            let said: String = said.split_whitespace().collect::<Vec<_>>().join(" ");
            let ordinal = text(result, row, "ordinal")
                .and_then(|at| at.parse::<i64>().ok())
                .unwrap_or(0);
            Some((
                person,
                super::run::clip(&said, most),
                text(result, row, "id"),
                text(result, row, "created_at"),
                ordinal,
            ))
        })
        .collect()
}

/// A chapter's lines a model would read, in order.
pub(super) async fn chapter(run: &mut Run<'_>, chapter: &Chapter) -> Result<Vec<Item>, AppError> {
    let (sql, parameters) = super::statements_search::dialogue_between(chapter.first, chapter.last);
    let scope = scope_of(run, chapter);
    let result = run.query(sql, parameters, Some(scope), MESSAGES).await?;
    let mut rows = rows(&result);
    keep_within(&mut rows, CHAPTER_BUDGET);
    let mut lines = Vec::new();
    for (person, said, message_id, at, _) in rows {
        let item = run.item(Item {
            kind: "line".into(),
            value: Some(if person { "person" } else { "agent" }.into()),
            text: said,
            source_id: chapter.source_id.clone(),
            node: chapter.node.clone(),
            chat_id: Some(chapter.chat_id.clone()),
            message_id,
            at,
            ..blank()
        });
        lines.push(item);
    }
    Ok(lines)
}

/// What the relevance test is shown of each chapter: its notes when it has
/// them, else the person's lines, cut to `shown` characters.
pub(super) async fn shown(
    run: &Run<'_>,
    chapters: &[&Chapter],
    shown: usize,
) -> Result<Vec<String>, AppError> {
    let mut chats: Vec<ChatRef> = Vec::new();
    for chapter in chapters {
        let chat = ChatRef {
            source_id: chapter.source_id.clone(),
            chat_id: chapter.chat_id.clone(),
        };
        if !chats.contains(&chat) {
            chats.push(chat);
        }
    }
    let scope = QueryScope {
        chats: Some(chats),
        turns: None,
        ..run.scope.clone()
    };
    let notes = run
        .query(
            super::statements_search::CHAPTER_NOTES.into(),
            BTreeMap::new(),
            Some(scope),
            4_000,
        )
        .await?;
    let mut per_chapter: BTreeMap<(String, String, String), String> = BTreeMap::new();
    for row in &notes.rows {
        let field = |name: &str| text(&notes, row, name);
        let (Some(source), Some(chat), Some(first)) =
            (field("source_id"), field("chat_id"), field("chapter"))
        else {
            continue;
        };
        let line = match field("subject") {
            Some(subject) => format!(
                "{}: {subject}: {}",
                field("kind").unwrap_or_default(),
                field("statement").unwrap_or_default()
            ),
            None => format!(
                "{}: {}",
                field("kind").unwrap_or_default(),
                field("statement").unwrap_or_default()
            ),
        };
        let held = per_chapter.entry((source, chat, first)).or_default();
        if held.chars().count() < shown {
            held.push_str(&line);
            held.push('\n');
        }
    }
    let mut spoken: BTreeMap<(String, String), Vec<Row>> = BTreeMap::new();
    let mut texts = Vec::new();
    for chapter in chapters {
        let key = (
            chapter.source_id.clone(),
            chapter.chat_id.clone(),
            chapter.message_id.clone(),
        );
        if let Some(notes) = per_chapter.get(&key) {
            texts.push(run.output.text(&super::run::clip(notes, shown)));
            continue;
        }
        let chat = (chapter.source_id.clone(), chapter.chat_id.clone());
        if !spoken.contains_key(&chat) {
            let scope = scope_of(run, chapter);
            let result = run
                .query(
                    super::statements::DIALOGUE.into(),
                    BTreeMap::new(),
                    Some(scope),
                    MESSAGES,
                )
                .await?;
            spoken.insert(chat.clone(), rows(&result));
        }
        let said: Vec<String> = spoken[&chat]
            .iter()
            .filter(|row| row.0 && (chapter.first..=chapter.last).contains(&row.4))
            .map(|row| row.1.clone())
            .collect();
        texts.push(run.output.text(&super::run::clip(&said.join("\n"), shown)));
    }
    Ok(texts)
}

/// Drop lines until a chapter fits its size: the agent's from the middle
/// first, then the person's, keeping the start and the end.
fn keep_within(rows: &mut Vec<Row>, budget: usize) {
    let size = |rows: &[Row]| rows.iter().map(|row| row.1.chars().count()).sum::<usize>();
    for person in [false, true] {
        while size(rows) > budget {
            let middle = rows.len() / 2;
            let Some(offset) = (0..rows.len())
                .map(|distance| {
                    if distance % 2 == 0 {
                        middle + distance / 2
                    } else {
                        middle.saturating_sub(distance / 2 + 1)
                    }
                })
                .filter(|&index| index > 0 && index + 1 < rows.len())
                .find(|&index| rows[index].0 == person)
            else {
                break;
            };
            rows.remove(offset);
        }
    }
    while size(rows) > budget && !rows.is_empty() {
        rows.remove(rows.len() / 2);
    }
}
