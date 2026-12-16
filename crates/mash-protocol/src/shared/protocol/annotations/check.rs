//! The checks every annotation passes before it is kept: the facets it must
//! have, plain one-line sentences, and a citation of a message of the chat
//! that holds the quoted words. The annotator applies them to name what to
//! correct; the service applies them again to what it is asked to keep.
use super::{Claim, Fact, Speaker};
use crate::records::citation;
use crate::shared::protocol::chapters::check_text;
use std::collections::HashMap;

/// Characters of one sentence about the chat. The annotator asks for at
/// most 200 and fits what it writes to 220; one sentence with no clause to
/// cut it at may run a little past.
pub const STATEMENT: (usize, usize) = (10, 260);
/// Characters of what a choice is about.
pub const SUBJECT: (usize, usize) = (2, 40);
/// Characters of a quote from the cited message.
pub const QUOTE: (usize, usize) = (3, 160);
/// Friction moments one chat may name.
pub const MAX_FRICTION: usize = 3;
/// Choices one chat may name.
pub const MAX_CHOICES: usize = 6;
/// Topic phrases one chat may name.
pub const MAX_TOPICS: usize = 5;
/// Words of a topic phrase.
pub const TOPIC_WORDS: (usize, usize) = (2, 6);
/// Characters of a topic phrase.
pub const TOPIC: (usize, usize) = (3, 60);

/// The chat's dialogue as the annotator read it: each message's speaker
/// and its masked text on one line.
#[derive(Default)]
pub struct Dialogue<'a> {
    lines: HashMap<&'a str, (Speaker, &'a str)>,
}

impl<'a> Dialogue<'a> {
    pub fn new(lines: impl IntoIterator<Item = (&'a str, Speaker, &'a str)>) -> Self {
        Self {
            lines: lines
                .into_iter()
                .map(|(id, by, text)| (id, (by, text)))
                .collect(),
        }
    }

    /// The dialogue of `lines` as they were read.
    pub fn of(lines: &'a [super::Line]) -> Self {
        Self::new(
            lines
                .iter()
                .map(|line| (line.message_id.as_str(), line.by, line.text.as_str())),
        )
    }
}

/// Every problem with `facts`, one a line, each naming its field as
/// `name(index)` does.
pub fn check_facts(
    facts: &[Fact],
    dialogue: &Dialogue<'_>,
    name: &dyn Fn(usize) -> String,
) -> Vec<String> {
    let mut problems = Vec::new();
    let count = |facet: &str| {
        facts
            .iter()
            .filter(|fact| fact.claim.facet() == facet)
            .count()
    };
    for (facet, most) in [
        ("goal", 1),
        ("outcome", 1),
        ("friction", MAX_FRICTION),
        ("choice", MAX_CHOICES),
        ("topic", MAX_TOPICS),
    ] {
        let found = count(facet);
        if facet == "goal" || facet == "outcome" {
            if found != 1 {
                problems.push(format!("{facet}: give exactly one; there are {found}."));
            }
        } else if found > most {
            problems.push(format!("{facet}: give at most {most}; there are {found}."));
        }
    }
    for (index, fact) in facts.iter().enumerate() {
        let field = name(index);
        if let Claim::Topic { phrase } = &fact.claim {
            problems.extend(topic_problem(&field, phrase));
            problems.extend(check_citation(&field, fact, dialogue));
            continue;
        }
        problems.extend(check_text(
            &format!("{field}.statement"),
            &fact.statement,
            STATEMENT,
        ));
        if let Some(subject) = fact.claim.subject() {
            problems.extend(check_text(&format!("{field}.subject"), subject, SUBJECT));
        }
        problems.extend(check_citation(&field, fact, dialogue));
    }
    problems
}

/// What is wrong with a topic phrase: a short noun phrase, plain text.
pub fn topic_problem(field: &str, phrase: &str) -> Option<String> {
    if let Some(problem) = check_text(&format!("{field}.phrase"), phrase, TOPIC)
        .into_iter()
        .next()
    {
        return Some(problem);
    }
    let words = phrase.split_whitespace().count();
    (words < TOPIC_WORDS.0 || words > TOPIC_WORDS.1).then(|| {
        format!(
            "{field}.phrase: name the topic in {} to {} words, such as \"delta ingestion protocol\".",
            TOPIC_WORDS.0, TOPIC_WORDS.1
        )
    })
}

/// What is wrong with one claim's citation, if anything: the quote is the
/// cited line's own words, and a goal or choice cites who it must.
pub fn check_citation(field: &str, fact: &Fact, dialogue: &Dialogue<'_>) -> Option<String> {
    let quote = &fact.quote;
    let length = quote.chars().count();
    if length < QUOTE.0 || length > QUOTE.1 || quote.chars().any(char::is_control) {
        return Some(format!(
            "{field}.quote: copy {} to {} characters of the cited line, on one line.",
            QUOTE.0, QUOTE.1
        ));
    }
    let Some((by, text)) = dialogue.lines.get(fact.message_id.as_str()) else {
        return Some(format!(
            "{field}.message: cite one of the lines given, by its reference."
        ));
    };
    let wanted = match fact.claim {
        Claim::Choice { .. } => Some(("the person's own line", &[Speaker::Person][..])),
        Claim::Goal { .. } => Some((
            "a line of the person or a prompt",
            &[Speaker::Person, Speaker::Prompt][..],
        )),
        Claim::Outcome { .. } | Claim::Friction | Claim::Topic { .. } => None,
    };
    if let Some((what, speakers)) = wanted
        && !speakers.contains(by)
    {
        return Some(format!("{field}.message: cite {what}, where it was said."));
    }
    if citation::find(text, quote).is_none() {
        return Some(format!(
            "{field}.quote: these words are not in the cited line; copy them exactly."
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::{ChoiceKind, Goal, Outcome};
    use super::*;

    fn fact(claim: Claim, message: &str, quote: &str) -> Fact {
        Fact {
            claim,
            statement: "The person asked for a quieter settings page.".into(),
            message_id: message.into(),
            quote: quote.into(),
            sources: Vec::new(),
        }
    }

    fn dialogue() -> Dialogue<'static> {
        Dialogue::new([
            (
                "p1",
                Speaker::Person,
                "make the settings page quieter, use Svelte",
            ),
            (
                "a1",
                Speaker::Agent,
                "Done: the page now shows only actionable items.",
            ),
            ("h1", Speaker::Prompt, "scheduled: run the nightly checks"),
        ])
    }

    fn sound() -> Vec<Fact> {
        vec![
            fact(
                Claim::Goal {
                    category: Goal::BuildFeature,
                },
                "p1",
                "settings page quieter",
            ),
            fact(
                Claim::Outcome {
                    value: Outcome::Done,
                },
                "a1",
                "only actionable items",
            ),
            fact(
                Claim::Choice {
                    kind: ChoiceKind::Technology,
                    subject: "Svelte".into(),
                },
                "p1",
                "use Svelte",
            ),
        ]
    }

    #[test]
    fn a_sound_annotation_passes() {
        let problems = check_facts(&sound(), &dialogue(), &|index| format!("facts[{index}]"));
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn every_failure_names_its_field() {
        let mut facts = sound();
        facts[0].message_id = "missing".into();
        facts[1].quote = "words never said".into();
        facts[2].message_id = "a1".into();
        facts[2].quote = "Done: the page".into();
        facts.push(fact(
            Claim::Outcome {
                value: Outcome::Partly,
            },
            "a1",
            "Done",
        ));
        facts[3].statement = "**bold**".into();
        let problems = check_facts(&facts, &dialogue(), &|index| format!("facts[{index}]"));
        let joined = problems.join("\n");
        for expected in [
            "outcome: give exactly one",
            "facts[0].message: cite one of the lines",
            "facts[1].quote: these words are not in the cited line",
            "facts[2].message: cite the person's own line",
            "facts[3].statement:",
        ] {
            assert!(joined.contains(expected), "{expected}\n{joined}");
        }
    }

    #[test]
    fn a_goal_may_rest_on_a_prompt_but_a_choice_may_not() {
        let mut facts = sound();
        facts[0].message_id = "h1".into();
        facts[0].quote = "run the nightly checks".into();
        let problems = check_facts(&facts, &dialogue(), &|index| format!("facts[{index}]"));
        assert!(problems.is_empty(), "{problems:?}");
    }
}
