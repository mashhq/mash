//! The chat pass's reply checked: claims resolved through the notes to
//! messages, the outcome cited in the ending and resting on the items that
//! show it, a summary resting on the chapter items that show it, specific
//! topics cited where they show, and every chapter named once.
use super::{ChatWritten, Draft, MIN_TOPICS, Noted, SUGGESTED, listed};
use crate::annotations::writer::{ending, fitted, plain, stray, unfinished};
use mash_history::store::{check_chain, check_summary, summary_text};
use mash_protocol::shared::protocol::annotations::{
    ChapterNote, Claim, Dialogue, Fact, ItemKind, Line, MAX_CHOICES, MAX_FRICTION, MAX_TOPICS,
    SUMMARY_CHARACTERS, Speaker, SummarySentence,
};
use mash_protocol::shared::protocol::chapters::check_names;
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
    let (_, shown) = ending::input(last);
    let outcome = outcome::outcome(
        &draft.outcome,
        &shown,
        (ids, &stored),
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
            fitted(&draft.goal.statement),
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
    let phrases: Vec<String> = draft
        .topics
        .iter()
        .map(|topic| plain(&topic.phrase))
        .collect();
    problems.extend(topics::repeated(&phrases));
    for (index, (topic, phrase)) in draft.topics.into_iter().zip(phrases).enumerate() {
        let mut sources = resolve(
            ids,
            &mut problems,
            &format!("topics[{index}].cites"),
            &topic.cites,
        );
        // The item whose own words show the subject goes first: the topic
        // is cited where the chat shows it.
        topics::clearest_first(&phrase, &mut sources, |id| {
            items
                .get(id)
                .map(|(_, statement, _, quote, _)| (quote.as_str(), statement.as_str()))
        });
        if topics::generic(&phrase) {
            problems.push(format!(
                "topics[{index}].phrase: name the subject the work was about, not a kind of work, a tool used along the way or a role."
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
    let mut summary: Vec<SummarySentence> = draft
        .summary
        .into_iter()
        .enumerate()
        .map(|(index, sentence)| SummarySentence {
            sources: resolve(
                ids,
                &mut problems,
                &format!("summary[{index}].cites"),
                &sentence.cites,
            ),
            statement: fitted(&sentence.statement),
        })
        .collect();
    shortened(&mut summary);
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

/// The stored ids `cites` name, with a problem for each id that is not one.
pub(super) fn resolve(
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

/// Leave out sentences of an overlong summary, the next to last first, so
/// it keeps what was set out to do and where the chat ended; a summary of
/// one or two sentences is left for the check to name.
fn shortened(summary: &mut Vec<SummarySentence>) {
    while summary.len() > 2 && summary_text(summary).chars().count() > SUMMARY_CHARACTERS {
        summary.remove(summary.len() - 2);
    }
}

mod outcome;
mod topics;
