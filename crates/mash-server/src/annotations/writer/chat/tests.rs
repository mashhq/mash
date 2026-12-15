//! The chat pass over chapter notes: claims resolve through the notes to
//! messages, nothing new is added, and topics are short noun phrases.
use super::*;
use mash_app::shared::protocol::annotations::{ChoiceKind, NoteItem};

fn item(kind: ItemKind, statement: &str, message: &str, by: Speaker, quote: &str) -> NoteItem {
    NoteItem {
        kind,
        statement: statement.into(),
        message_id: message.into(),
        by,
        quote: quote.into(),
    }
}

fn notes() -> Vec<ChapterNote> {
    vec![
        ChapterNote {
            message_id: "p1".into(),
            last_ordinal: 3,
            messages: 4,
            items: vec![
                item(
                    ItemKind::Sentence,
                    "The agent looked at the sidebar first.",
                    "a1",
                    Speaker::Agent,
                    "looked at",
                ),
                item(
                    ItemKind::Sentence,
                    "The person asked for a quieter sidebar.",
                    "p1",
                    Speaker::Person,
                    "quieter sidebar",
                ),
                item(
                    ItemKind::Friction,
                    "The first layout was undone.",
                    "a2",
                    Speaker::Agent,
                    "undone",
                ),
            ],
        },
        ChapterNote {
            message_id: "p5".into(),
            last_ordinal: 9,
            messages: 5,
            items: vec![
                item(
                    ItemKind::Sentence,
                    "The sidebar shipped with icons.",
                    "a9",
                    Speaker::Agent,
                    "shipped",
                ),
                item(
                    ItemKind::Choice {
                        choice: ChoiceKind::Design,
                        subject: "sidebar icons".into(),
                    },
                    "The person chose icons over labels.",
                    "p5",
                    Speaker::Person,
                    "icons please",
                ),
            ],
        },
    ]
}

fn draft(goal: &[&str], topics: &serde_json::Value) -> Draft {
    serde_json::from_value(serde_json::json!({
        "goal": {"category": "build_feature", "statement": "The person set out to make the sidebar quieter.", "cites": goal},
        "outcome": {"value": "done", "statement": "The quieter sidebar shipped with icons.", "cites": ["c2.s1"]},
        "summary": [
            {"statement": "The person asked for a quieter dashboard sidebar.", "cites": ["c1.s1"]},
            {"statement": "The quieter sidebar shipped with icons.", "cites": ["c2.s1"]}
        ],
        "chapters": [
            {"n": 1, "title": "Quieting the sidebar", "description": "The person asked for a quieter sidebar."},
            {"n": 2, "title": "Shipping sidebar icons", "description": "The sidebar shipped with icons."}
        ],
        "friction": ["c1.f1"],
        "choices": ["c2.k1"],
        "topics": topics,
    }))
    .unwrap()
}

#[test]
fn claims_rest_on_notes_and_a_goal_on_what_the_person_asked() {
    let stored = notes();
    let noted: Vec<(usize, &ChapterNote)> =
        stored.iter().enumerate().map(|(i, n)| (i + 1, n)).collect();
    let (_, ids) = input(&noted);
    let topics = serde_json::json!([
        {"phrase": "dashboard sidebar icons", "cites": ["c2.s1"]},
        {"phrase": "quiet interface design", "cites": ["c1.s2"]}
    ]);
    let written = check(draft(&["c1.s1", "c1.s2"], &topics), &ids, &noted).unwrap();
    let goal = &written.facts[0];
    // The person's sentence goes first, and gives the message and quote.
    assert_eq!(goal.sources, ["p1#1", "p1#0"]);
    assert_eq!(
        (goal.message_id.as_str(), goal.quote.as_str()),
        ("p1", "quieter sidebar")
    );
    let topic = written
        .facts
        .iter()
        .find(|fact| fact.claim.facet() == "topic")
        .unwrap();
    assert_eq!(topic.sources, ["p5#0"]);
    assert_eq!(written.titles.len(), 2);
    assert_eq!(check_chain(&written.facts, &stored).len(), 0);
    // The summary is cited sentence by sentence.
    assert_eq!(written.summary[1].sources, ["p5#0"]);
    assert_eq!(check_summary(&written.summary, &stored).len(), 0);

    // A goal resting only on the agent's words, an id never given and a
    // one-word topic are refused.
    let agent = check(draft(&["c1.s1"], &topics), &ids, &noted).unwrap_err();
    assert!(agent.contains("goal rests first"), "{agent}");
    let unknown = check(draft(&["c9.s1"], &topics), &ids, &noted).unwrap_err();
    assert!(unknown.contains("c9.s1"), "{unknown}");
    let vague = serde_json::json!([
        {"phrase": "coding", "cites": ["c2.s1"]},
        {"phrase": "quiet interface design", "cites": ["c1.s2"]}
    ]);
    let vague = check(draft(&["c1.s2"], &vague), &ids, &noted).unwrap_err();
    assert!(vague.contains("phrase"), "{vague}");
    // A summary sentence resting on a friction item, or on nothing known.
    let mut uncited = draft(&["c1.s1", "c1.s2"], &topics);
    uncited.summary[0].cites = vec!["c1.f1".to_owned()];
    uncited.summary[1].cites = vec!["c7.s1".to_owned()];
    let uncited = check(uncited, &ids, &noted).unwrap_err();
    assert!(
        uncited.contains("summary[0]: rest only on sentence items"),
        "{uncited}"
    );
    assert!(uncited.contains("summary[1].cites: c7.s1"), "{uncited}");
}
