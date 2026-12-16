//! What every chapter note and every annotation written over notes must be,
//! checked by the annotator to name what to correct and again by the store
//! before it keeps anything.
use crate::shared::protocol::annotations::{
    ChapterNote, Claim, Dialogue, Fact, ItemKind, NOTE_CHOICES, NOTE_FRICTION, NOTE_SENTENCES,
    NoteItem, STATEMENT, SUBJECT, SUMMARY_CHARACTERS, SUMMARY_SENTENCES, Speaker, SummarySentence,
    check_citation, topic_problem,
};
use crate::shared::protocol::chapters::check_text;
use std::collections::HashMap;

/// Every problem with one chapter's note, one a line: one to four summary
/// sentences, at most three friction moments and four choices, each a plain
/// sentence citing a line of the chapter with its own words, a choice the
/// person's own line.
pub fn check_note(items: &[NoteItem], dialogue: &Dialogue<'_>) -> Vec<String> {
    let mut problems = Vec::new();
    let count = |kind: &str| {
        items
            .iter()
            .filter(|item| item.kind.as_str() == kind)
            .count()
    };
    let sentences = count("sentence");
    if sentences < NOTE_SENTENCES.0 || sentences > NOTE_SENTENCES.1 {
        problems.push(format!(
            "summary: give {} to {} sentences; there are {sentences}.",
            NOTE_SENTENCES.0, NOTE_SENTENCES.1
        ));
    }
    if count("friction") > NOTE_FRICTION {
        problems.push(format!("friction: give at most {NOTE_FRICTION}."));
    }
    if count("choice") > NOTE_CHOICES {
        problems.push(format!("choices: give at most {NOTE_CHOICES}."));
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for item in items {
        let (name, claim) = match &item.kind {
            ItemKind::Sentence => ("summary", Claim::Friction),
            ItemKind::Friction => ("friction", Claim::Friction),
            ItemKind::Choice { choice, subject } => (
                "choices",
                Claim::Choice {
                    kind: *choice,
                    subject: subject.clone(),
                },
            ),
        };
        let index = seen.entry(name).or_default();
        let field = format!("{name}[{index}]");
        *index += 1;
        problems.extend(check_text(
            &format!("{field}.statement"),
            &item.statement,
            STATEMENT,
        ));
        if let ItemKind::Choice { subject, .. } = &item.kind {
            problems.extend(check_text(&format!("{field}.subject"), subject, SUBJECT));
        }
        let fact = Fact {
            claim,
            statement: item.statement.clone(),
            message_id: item.message_id.clone(),
            quote: item.quote.clone(),
            sources: Vec::new(),
        };
        problems.extend(
            check_citation(&field, &fact, dialogue)
                .map(|problem| problem.replacen(".message:", ".line:", 1)),
        );
    }
    problems
}

/// Every problem with a chat's facts written over `notes`: each claim names
/// the items it rests on and takes its message and quote from the first; a
/// friction moment or choice is one chapter item as it was written; goal,
/// outcome and topics rest on any chapter items (an outcome may show in a
/// snag, a topic in a choice), a goal first on one citing the person or a
/// prompt; one goal and one outcome. An outcome may instead cite a line of
/// the chat's `ending` the chat pass was shown, with its own words, and rest
/// on items besides or none.
pub fn check_chain(facts: &[Fact], notes: &[ChapterNote], ending: &Dialogue<'_>) -> Vec<String> {
    let items: HashMap<String, &NoteItem> = notes
        .iter()
        .flat_map(|note| {
            note.items
                .iter()
                .enumerate()
                .map(|(ordinal, item)| (note.item_id(ordinal), item))
        })
        .collect();
    let mut problems = Vec::new();
    for (index, fact) in facts.iter().enumerate() {
        let field = format!("facts[{index}]");
        if let Claim::Topic { phrase } = &fact.claim {
            problems.extend(topic_problem(&field, phrase));
        }
        if let Some(own) = cited_in_ending(&field, fact, &items, ending) {
            problems.extend(own);
            continue;
        }
        let Some(first) = fact.sources.first() else {
            problems.push(format!("{field}: name the chapter items it rests on."));
            continue;
        };
        let mut cited = Vec::new();
        for source in &fact.sources {
            match items.get(source) {
                Some(item) => cited.push(*item),
                None => problems.push(format!(
                    "{field}: {source} is not an item of the chapter notes."
                )),
            }
        }
        let Some(head) = items.get(first) else {
            continue;
        };
        if head.message_id != fact.message_id || head.quote != fact.quote {
            problems.push(format!(
                "{field}: its message and quote must be those of {first}."
            ));
        }
        let wanted = match &fact.claim {
            Claim::Friction => Some("friction"),
            Claim::Choice { .. } => Some("choice"),
            Claim::Goal { .. } | Claim::Outcome { .. } | Claim::Topic { .. } => None,
        };
        if let Some(wanted) = wanted
            && cited.iter().any(|item| item.kind.as_str() != wanted)
        {
            problems.push(format!("{field}: rest only on {wanted} items."));
        }
        if matches!(fact.claim, Claim::Friction | Claim::Choice { .. })
            && (fact.sources.len() != 1 || head.statement != fact.statement)
        {
            problems.push(format!(
                "{field}: a friction moment or choice is one chapter item as it was written."
            ));
        }
        if let (
            Claim::Choice { kind, subject },
            ItemKind::Choice {
                choice,
                subject: own,
            },
        ) = (&fact.claim, &head.kind)
            && (kind != choice || subject != own)
        {
            problems.push(format!(
                "{field}: a choice keeps its item's kind and subject."
            ));
        }
        if matches!(fact.claim, Claim::Goal { .. }) && head.by == Speaker::Agent {
            problems.push(format!(
                "{field}: a goal rests first on an item citing what the person or a prompt said."
            ));
        }
        if matches!(fact.claim, Claim::Goal { .. } | Claim::Outcome { .. }) {
            problems.extend(check_text(
                &format!("{field}.statement"),
                &fact.statement,
                STATEMENT,
            ));
        }
    }
    for facet in ["goal", "outcome"] {
        let found = facts
            .iter()
            .filter(|fact| fact.claim.facet() == facet)
            .count();
        if found != 1 {
            problems.push(format!("{facet}: give exactly one; there are {found}."));
        }
    }
    problems
}

/// For an outcome cited in the ending rather than at its first item, every
/// problem with it: its words in the ending's line, items it also rests on
/// and its statement.
fn cited_in_ending(
    field: &str,
    fact: &Fact,
    items: &HashMap<String, &NoteItem>,
    ending: &Dialogue<'_>,
) -> Option<Vec<String>> {
    let own = matches!(fact.claim, Claim::Outcome { .. })
        && fact
            .sources
            .first()
            .and_then(|first| items.get(first))
            .is_none_or(|head| head.message_id != fact.message_id || head.quote != fact.quote);
    if !own {
        return None;
    }
    let mut problems: Vec<String> = check_citation(field, fact, ending).into_iter().collect();
    for source in &fact.sources {
        if !items.contains_key(source) {
            problems.push(format!(
                "{field}: {source} is not an item of the chapter notes."
            ));
        }
    }
    problems.extend(check_text(
        &format!("{field}.statement"),
        &fact.statement,
        STATEMENT,
    ));
    Some(problems)
}

/// Every problem with a chat's summary written over `notes`: one to four
/// plain sentences, at most 600 characters together, each resting on one to
/// six summary sentences of the notes.
pub fn check_summary(sentences: &[SummarySentence], notes: &[ChapterNote]) -> Vec<String> {
    let kinds: HashMap<String, &str> = notes
        .iter()
        .flat_map(|note| {
            note.items
                .iter()
                .enumerate()
                .map(|(ordinal, item)| (note.item_id(ordinal), item.kind.as_str()))
        })
        .collect();
    let mut problems = Vec::new();
    if sentences.len() < SUMMARY_SENTENCES.0 || sentences.len() > SUMMARY_SENTENCES.1 {
        problems.push(format!(
            "summary: give {} to {} sentences; there are {}.",
            SUMMARY_SENTENCES.0,
            SUMMARY_SENTENCES.1,
            sentences.len()
        ));
    }
    if summary_text(sentences).chars().count() > SUMMARY_CHARACTERS {
        problems.push(format!(
            "summary: keep it to {SUMMARY_CHARACTERS} characters."
        ));
    }
    for (index, sentence) in sentences.iter().enumerate() {
        let field = format!("summary[{index}]");
        problems.extend(check_text(
            &format!("{field}.statement"),
            &sentence.statement,
            STATEMENT,
        ));
        if sentence.sources.is_empty() || sentence.sources.len() > 6 {
            problems.push(format!(
                "{field}: name one to six chapter sentences it rests on."
            ));
        }
        for source in &sentence.sources {
            match kinds.get(source) {
                None => problems.push(format!(
                    "{field}: {source} is not an item of the chapter notes."
                )),
                Some(&kind) if kind != "sentence" => {
                    problems.push(format!("{field}: rest only on sentence items."));
                }
                Some(_) => {}
            }
        }
    }
    problems
}

/// The summary as one paragraph, as it is shown.
pub fn summary_text(sentences: &[SummarySentence]) -> String {
    sentences
        .iter()
        .map(|sentence| sentence.statement.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}
