//! The chat pass's reply checked: claims resolved through the notes to
//! messages, the outcome cited in the ending and resting on the items that
//! show it, a summary resting on the chapter items that show it, specific
//! topics cited where they show, and every chapter named once.
use super::{ChatWritten, Draft, MIN_TOPICS, Noted, SUGGESTED, listed};
use crate::annotations::writer::{ending, fitted, misworded, plain, stray, unfinished};
use mash_history::store::{check_chain, check_summary, summary_text};
use mash_protocol::shared::protocol::annotations::{
    ChapterNote, Claim, Dialogue, Fact, ItemKind, Line, MAX_CHOICES, MAX_FRICTION, MAX_TOPICS,
    SUMMARY_CHARACTERS, Speaker, SummarySentence, topic_problem,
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
    // A phrase of the wrong shape (too many words) or repeating another's
    // subject is left out while enough others remain, rather than refusing
    // the chat for it.
    let repeats = topics::repeated(&phrases);
    let left_out: HashSet<usize> = phrases
        .iter()
        .enumerate()
        .filter(|(_, phrase)| topic_problem("topic", phrase).is_some())
        .map(|(index, _)| index)
        .chain(repeats.iter().map(|(index, _)| *index))
        .collect();
    let spare = phrases.len() - left_out.len() >= MIN_TOPICS;
    if !spare {
        problems.extend(repeats.into_iter().map(topics::repeat_problem));
    }
    for (index, (topic, phrase)) in draft.topics.into_iter().zip(phrases).enumerate() {
        if spare && left_out.contains(&index) {
            continue;
        }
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
    // An outcome stated as its bare value ("Done.") says no more than the
    // value: the summary's last sentence, which says where the chat ended,
    // stands for it.
    if facts[1].statement.split_whitespace().count() < 3
        && let Some(ending) = draft.summary.last()
    {
        facts[1].statement = fitted(&ending.statement);
    }
    problems.extend(check_chain(&facts, &stored, &Dialogue::of(last)));
    let mut summary: Vec<SummarySentence> = draft
        .summary
        .into_iter()
        .enumerate()
        .map(|(index, sentence)| SummarySentence {
            sources: summary_sources(
                (ids, &shown, &stored),
                &mut problems,
                &format!("summary[{index}].cites"),
                &sentence.cites,
            ),
            statement: fitted(&sentence.statement),
        })
        .collect();
    rested(&mut summary, &facts[1].sources);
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
        problems.extend(misworded(&format!("{field}.statement"), statement));
    }
    let phrases = facts.iter().filter_map(|fact| match &fact.claim {
        Claim::Topic { phrase } => Some(phrase),
        _ => None,
    });
    for (index, phrase) in phrases.enumerate() {
        problems.extend(misworded(&format!("topics[{index}].phrase"), phrase));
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
    for (n, title, description) in &chapters {
        problems.extend(misworded(&format!("chapters[{n}].title"), title));
        problems.extend(misworded(
            &format!("chapters[{n}].description"),
            description,
        ));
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

/// What a summary sentence's cites are read against: the short ids, the
/// ending's lines by their refs, and the notes.
type Read<'a> = (
    &'a HashMap<String, String>,
    &'a [(String, &'a Line)],
    &'a [ChapterNote],
);

/// The stored ids a summary sentence's `cites` name: a ref of the ending
/// (eN), which the summary may not cite, stands for the note items citing
/// that line's message, and is dropped when none does; an id that is
/// neither is a problem.
fn summary_sources(
    (ids, shown, notes): Read<'_>,
    problems: &mut Vec<String>,
    field: &str,
    cites: &[String],
) -> Vec<String> {
    let mut sources: Vec<String> = Vec::new();
    for cite in cites {
        let found = match ids.get(cite.trim()) {
            Some(stored) => vec![stored.clone()],
            None => {
                if let Some((_, line)) = shown.iter().find(|(own, _)| own == cite.trim()) {
                    outcome::items_citing(notes, &line.message_id)
                } else {
                    problems.push(format!("{field}: {cite} is not an id of the input."));
                    Vec::new()
                }
            }
        };
        for source in found {
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
    }
    sources.truncate(SUMMARY_SOURCES);
    sources
}

/// A summary sentence left resting on nothing once its ending refs were
/// dropped: the last, where the chat ended, rests on the outcome's items;
/// another is left out while others remain.
fn rested(summary: &mut Vec<SummarySentence>, outcome: &[String]) {
    if let Some(last) = summary.last_mut()
        && last.sources.is_empty()
    {
        last.sources = outcome.iter().take(SUMMARY_SOURCES).cloned().collect();
    }
    let mut index = 0;
    while index + 1 < summary.len() {
        if summary[index].sources.is_empty() && summary.len() > 1 {
            summary.remove(index);
        } else {
            index += 1;
        }
    }
}

/// Items one summary sentence rests on at most.
const SUMMARY_SOURCES: usize = 6;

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
