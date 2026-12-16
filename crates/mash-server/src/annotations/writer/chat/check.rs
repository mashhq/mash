//! The chat pass's reply checked: claims resolved through the notes to
//! messages, the outcome cited in the ending, a summary resting on chapter
//! sentences, specific topics, and every chapter named once.
use super::{ChatWritten, Draft, DraftOutcome, MIN_TOPICS, Noted, SUGGESTED, listed};
use crate::annotations::writer::{ending, plain, quote, stray, unfinished};
use mash_app::shared::protocol::annotations::{
    ChapterNote, Claim, Dialogue, Fact, ItemKind, Line, MAX_CHOICES, MAX_FRICTION, MAX_TOPICS,
    Speaker, SummarySentence,
};
use mash_app::shared::protocol::chapters::check_names;
use mash_app::shared::server::store::{check_chain, check_summary, summary_text};
use std::collections::{HashMap, HashSet};
/// The reply as facts (goal, outcome, friction, choices, topics) with the
/// summary and titles; or every problem with it, one a line.
#[expect(
    clippy::too_many_lines,
    reason = "one reply's claims, chapters and topics are checked together"
)]
pub(super) fn check(
    draft: Draft,
    ids: &HashMap<String, String>,
    notes: &Noted<'_>,
    last: &[Line],
) -> Result<ChatWritten, String> {
    let stored: Vec<ChapterNote> = notes.iter().map(|(_, note)| (*note).clone()).collect();
    let items: HashMap<String, (ItemKind, String, String, String, Speaker)> = stored
        .iter()
        .flat_map(|note| {
            note.items.iter().enumerate().map(|(ordinal, item)| {
                (
                    note.item_id(ordinal),
                    (
                        item.kind.clone(),
                        item.statement.clone(),
                        item.message_id.clone(),
                        item.quote.clone(),
                        item.by,
                    ),
                )
            })
        })
        .collect();
    let mut problems = Vec::new();
    let head = |sources: &[String]| {
        sources.first().and_then(|id| items.get(id)).map_or(
            (String::new(), String::new()),
            |(_, _, message, quote, _)| (message.clone(), quote.clone()),
        )
    };
    let mut goal_sources = resolve(ids, &mut problems, "goal.cites", &draft.goal.cites);
    // The goal rests first on what the person or a prompt said, when it cites it.
    if let Some(position) = goal_sources
        .iter()
        .position(|id| items.get(id).is_some_and(|item| item.4 != Speaker::Agent))
    {
        goal_sources[..=position].rotate_right(1);
    } else if !goal_sources.is_empty() {
        // Name the items that could go first, so the correction can.
        let asked: Vec<String> = listed(notes)
            .into_iter()
            .filter(|(_, _, _, item)| item.by != Speaker::Agent)
            .map(|(_, short, _, _)| short)
            .take(SUGGESTED)
            .collect();
        problems.push(if asked.is_empty() {
            "goal.cites: no item cites the person or a prompt; cite the item that says what was asked first.".to_owned()
        } else {
            format!(
                "goal.cites: cite first an item with by person or prompt that says what was asked, such as {}.",
                asked.join(", ")
            )
        });
    }
    let outcome_sources = resolve(ids, &mut problems, "outcome.cites", &draft.outcome.cites);
    let (_, shown) = ending::input(last);
    let outcome = outcome(
        &draft.outcome,
        (&shown, ids),
        outcome_sources,
        goal_sources.first(),
        &mut problems,
    );
    let claimed = |claim, statement, sources: Vec<String>| {
        let (message_id, quote) = head(&sources);
        Fact {
            claim,
            statement,
            message_id,
            quote,
            sources,
        }
    };
    let mut facts = vec![
        claimed(
            Claim::Goal {
                category: draft.goal.category,
            },
            plain(&draft.goal.statement),
            goal_sources,
        ),
        match outcome {
            Ok(fact) => fact,
            Err((claim, statement, sources)) => claimed(claim, statement, sources),
        },
    ];
    let mut chosen = HashSet::new();
    for (field, list, most) in [
        ("friction", &draft.friction, MAX_FRICTION),
        ("choices", &draft.choices, MAX_CHOICES),
    ] {
        if list.len() > most {
            problems.push(format!("{field}: give at most {most}."));
        }
        for id in resolve(ids, &mut problems, field, list) {
            // An id given twice is kept once.
            if !chosen.insert(id.clone()) {
                continue;
            }
            let Some((kind, statement, message_id, quote, _)) = items.get(&id) else {
                continue;
            };
            let claim = match kind {
                ItemKind::Friction => Claim::Friction,
                ItemKind::Choice { choice, subject } => Claim::Choice {
                    kind: *choice,
                    subject: subject.clone(),
                },
                // A summary sentence named as friction or a choice is left
                // out: the chat's friction and choices are the notes' own.
                ItemKind::Sentence => continue,
            };
            facts.push(Fact {
                claim,
                statement: statement.clone(),
                message_id: message_id.clone(),
                quote: quote.clone(),
                sources: vec![id],
            });
        }
    }
    if draft.topics.len() < MIN_TOPICS || draft.topics.len() > MAX_TOPICS {
        problems.push(format!(
            "topics: give {MIN_TOPICS} to {MAX_TOPICS}; there are {}.",
            draft.topics.len()
        ));
    }
    for (index, topic) in draft.topics.into_iter().enumerate() {
        let sources = resolve(
            ids,
            &mut problems,
            &format!("topics[{index}].cites"),
            &topic.cites,
        );
        let phrase = plain(&topic.phrase);
        if generic(&phrase) {
            problems.push(format!(
                "topics[{index}].phrase: name the subject the work was about, not a kind of work or a role."
            ));
        }
        facts.push(claimed(
            Claim::Topic {
                phrase: phrase.clone(),
            },
            phrase,
            sources,
        ));
    }
    problems.extend(check_chain(&facts, &stored, &Dialogue::of(last)));
    let sentence_kind = |id: &String| matches!(items.get(id), Some((ItemKind::Sentence, ..)));
    let mut summary: Vec<SummarySentence> = draft
        .summary
        .into_iter()
        .enumerate()
        .map(|(index, sentence)| {
            let mut sources = resolve(
                ids,
                &mut problems,
                &format!("summary[{index}].cites"),
                &sentence.cites,
            );
            // A friction or choice item cited beside a sentence is left
            // out: the summary rests on the notes' sentences.
            if sources.iter().any(sentence_kind) {
                sources.retain(sentence_kind);
            }
            SummarySentence {
                sources,
                statement: plain(&sentence.statement),
            }
        })
        .collect();
    // A sentence resting on friction or choices alone is left out when
    // another rests on the notes' sentences.
    let rests = |sentence: &SummarySentence| sentence.sources.iter().any(sentence_kind);
    if summary.iter().any(rests) {
        summary.retain(|sentence| {
            rests(sentence) || sentence.sources.iter().any(|id| !items.contains_key(id))
        });
    }
    problems.extend(check_summary(&summary, &stored));
    for (field, statement) in [
        ("goal".to_owned(), &facts[0].statement),
        ("outcome".to_owned(), &facts[1].statement),
    ]
    .into_iter()
    .chain(
        summary
            .iter()
            .enumerate()
            .map(|(index, sentence)| (format!("summary[{index}]"), &sentence.statement)),
    ) {
        problems.extend(unfinished(&field, statement));
        problems.extend(stray(&field, statement));
    }
    let chapters: Vec<(usize, String, String)> = draft
        .chapters
        .into_iter()
        .map(|chapter| {
            (
                chapter.n,
                plain(&chapter.title),
                plain(&chapter.description),
            )
        })
        .collect();
    let wanted: HashSet<usize> = notes.iter().map(|(n, _)| *n).collect();
    let mut named = HashSet::new();
    for (n, _, _) in &chapters {
        if !wanted.contains(n) {
            problems.push(format!("chapters: n={n} is not a chapter of the input."));
        } else if !named.insert(*n) {
            problems.push(format!("chapters: chapter {n} is named twice."));
        }
    }
    if named.len() != wanted.len() {
        problems.push("chapters: name every chapter of the input.".to_owned());
    }
    problems.extend(check_names(
        &summary_text(&summary),
        chapters
            .iter()
            .map(|(n, title, description)| (*n, title.as_str(), description.as_str())),
    ));
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    Ok(ChatWritten {
        facts,
        summary,
        titles: chapters,
    })
}

/// The outcome as a fact: cited at the ending's line it names, with its
/// words there, or resting first on the item it names, never on the request
/// the goal rests on; or, for the item, its claim, statement and sources.
fn outcome(
    draft: &DraftOutcome,
    (shown, ids): (&[(String, &Line)], &HashMap<String, String>),
    mut sources: Vec<String>,
    request: Option<&String>,
    problems: &mut Vec<String>,
) -> Result<Fact, (Claim, String, Vec<String>)> {
    let claim = Claim::Outcome { value: draft.value };
    let statement = plain(&draft.statement);
    let line = draft.line.trim();
    if let Some((_, cited)) = shown.iter().find(|(reference, _)| reference == line) {
        // A quote with slips is kept as the line's own words.
        let quote = quote::located(&cited.text, &draft.quote)
            .map_or_else(|| plain(&draft.quote), str::to_owned);
        return Ok(Fact {
            claim,
            statement,
            message_id: cited.message_id.clone(),
            quote,
            sources,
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

/// Whether a topic phrase names only a kind of work, a role or the chat
/// itself, with no subject of its own.
fn generic(phrase: &str) -> bool {
    const WORDS: &[&str] = &[
        "a",
        "agent",
        "agents",
        "and",
        "assistant",
        "bug",
        "bugs",
        "build",
        "builds",
        "change",
        "changes",
        "chat",
        "ci",
        "cleanup",
        "code",
        "codebase",
        "coding",
        "debug",
        "debugging",
        "development",
        "docs",
        "documentation",
        "error",
        "errors",
        "failure",
        "failures",
        "feature",
        "features",
        "fix",
        "fixes",
        "fixing",
        "for",
        "general",
        "guidelines",
        "help",
        "implementation",
        "improvement",
        "improvements",
        "instructions",
        "issue",
        "issues",
        "maintenance",
        "misc",
        "new",
        "of",
        "project",
        "prompt",
        "refactor",
        "refactoring",
        "repo",
        "repository",
        "review",
        "role",
        "session",
        "setup",
        "software",
        "system",
        "task",
        "tasks",
        "test",
        "testing",
        "tests",
        "the",
        "update",
        "updates",
        "various",
        "work",
        "workflow",
    ];
    phrase
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .all(|word| WORDS.contains(&word.to_lowercase().as_str()))
}

/// The stored ids `cites` name, with a problem for each id that is not one.
fn resolve(
    ids: &HashMap<String, String>,
    problems: &mut Vec<String>,
    field: &str,
    cites: &[String],
) -> Vec<String> {
    cites
        .iter()
        .filter_map(|short| {
            let found = ids.get(short).cloned();
            if found.is_none() {
                problems.push(format!("{field}: {short} is not an id of the input."));
            }
            found
        })
        .collect()
}
