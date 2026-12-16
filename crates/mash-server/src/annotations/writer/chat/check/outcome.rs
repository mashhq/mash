//! The chat's outcome as a fact: cited at the ending's line that shows it,
//! with its words there, and resting on the note items that show where the
//! work stood; or, where no ending line shows it, at the item that does.
use super::super::DraftOutcome;
use super::resolve;
use crate::annotations::writer::{fitted, plain, quote};
use mash_protocol::shared::protocol::annotations::{ChapterNote, Claim, Fact, ItemKind, Line};
use std::collections::HashMap;

/// Items an outcome rests on at most.
const SOURCES: usize = 6;

/// The outcome cited at the ending's line it names, its sources the items
/// citing that line's message first, then those it cites, never the request
/// the goal rests on, and else the last chapter's last sentence; or, cited
/// at an item, its claim, statement and sources for the chain's check. A
/// ref of the ending given among `cites` is read as the line when `line`
/// names neither a line nor an item, and a quote not in the line it names
/// is read in the one ending line that holds it, else as the note item
/// whose quote holds it, else as the longest run of it the line holds.
pub(super) fn outcome(
    draft: &DraftOutcome,
    shown: &[(String, &Line)],
    (ids, notes): (&HashMap<String, String>, &[ChapterNote]),
    request: Option<&String>,
    problems: &mut Vec<String>,
) -> Result<Fact, (Claim, String, Vec<String>)> {
    let claim = Claim::Outcome { value: draft.value };
    let statement = fitted(&draft.statement);
    let at = |reference: &str| shown.iter().position(|(own, _)| own == reference.trim());
    let (lines, items): (Vec<String>, Vec<String>) = draft
        .cites
        .iter()
        .cloned()
        .partition(|cite| at(cite).is_some());
    let mut sources = resolve(ids, problems, "outcome.cites", &items);
    sources.retain(|source| Some(source) != request);
    let mut line = draft.line.trim();
    if at(line).is_none()
        && !ids.contains_key(line)
        && let Some(first) = lines.first()
    {
        line = first.trim();
    }
    if let Some(index) = at(line) {
        // A quote no ending line holds may be a note item's: the outcome
        // then rests on that item, as one shown in no ending line does.
        let found = located(shown, index, &draft.quote);
        let holding = found
            .is_none()
            .then(|| item_quoting(notes, &draft.quote))
            .flatten()
            .filter(|item| Some(item) != request);
        if let Some(item) = holding {
            sources.retain(|source| *source != item);
            sources.insert(0, item);
            return Err((claim, statement, sources));
        }
        let (cited, quote) = found.unwrap_or_else(|| {
            let named = shown[index].1;
            let quote = quote::overlap(&named.text, &draft.quote)
                .map_or_else(|| plain(&draft.quote), str::to_owned);
            (named, quote)
        });
        let mut rested: Vec<String> = items_citing(notes, &cited.message_id);
        for source in sources {
            if !rested.contains(&source) {
                rested.push(source);
            }
        }
        if rested.is_empty() {
            rested.extend(last_sentence(notes));
        }
        rested.truncate(SOURCES);
        return Ok(Fact {
            claim,
            statement,
            message_id: cited.message_id.clone(),
            quote,
            sources: rested,
        });
    }
    match ids.get(line) {
        Some(item) if Some(item) == request => problems.push(format!(
            "outcome.line: {line} is the request; give the line that shows how it ended."
        )),
        Some(item) => {
            sources.retain(|source| source != item);
            sources.insert(0, item.clone());
        }
        None => problems.push(format!(
            "outcome.line: {line} is neither a ref of the ending (eN) nor an id of the input."
        )),
    }
    Err((claim, statement, sources))
}

/// The ending's line a quote is read in, and the quote as that line's own
/// words: the line named when it holds them, else the one other line that
/// does; `None` when no line holds them.
fn located<'a>(
    shown: &[(String, &'a Line)],
    index: usize,
    quoted: &str,
) -> Option<(&'a Line, String)> {
    let named = shown[index].1;
    if let Some(found) = quote::located(&named.text, quoted) {
        return Some((named, found.to_owned()));
    }
    let holding: Vec<(&Line, &str)> = shown
        .iter()
        .filter_map(|(_, line)| quote::located(&line.text, quoted).map(|found| (*line, found)))
        .collect();
    match holding.as_slice() {
        [(line, found)] => Some((line, (*found).to_owned())),
        _ => None,
    }
}

/// The id of the first note item whose own quote holds `quoted`.
fn item_quoting(notes: &[ChapterNote], quoted: &str) -> Option<String> {
    notes.iter().find_map(|note| {
        note.items
            .iter()
            .position(|item| quote::located(&item.quote, quoted).is_some())
            .map(|ordinal| note.item_id(ordinal))
    })
}

/// The ids of the note items that cite `message`, in order.
pub(super) fn items_citing(notes: &[ChapterNote], message: &str) -> Vec<String> {
    notes
        .iter()
        .flat_map(|note| {
            note.items
                .iter()
                .enumerate()
                .filter(|(_, item)| item.message_id == message)
                .map(|(ordinal, _)| note.item_id(ordinal))
        })
        .collect()
}

/// The last chapter's last summary sentence: where its work stood.
fn last_sentence(notes: &[ChapterNote]) -> Option<String> {
    let note = notes.last()?;
    let (ordinal, _) = note
        .items
        .iter()
        .enumerate()
        .rfind(|(_, item)| matches!(item.kind, ItemKind::Sentence))?;
    Some(note.item_id(ordinal))
}
