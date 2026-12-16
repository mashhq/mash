//! The chat pass over chapter notes and the ending: claims resolve through
//! the notes to messages, the outcome to the ending line it names, nothing
//! new is added, and topics are short noun phrases naming a subject.
use super::*;
use mash_history::store::{check_chain, check_summary};
use mash_protocol::shared::protocol::annotations::{ChoiceKind, Dialogue, NoteItem, Speaker};

/// The chat's last lines: the person's last request and the agent's report.
fn last() -> Vec<Line> {
    let line = |id: &str, ordinal, by, text: &str| Line {
        message_id: id.into(),
        ordinal,
        by,
        text: text.into(),
    };
    vec![
        line("p8", 8, Speaker::Person, "ship the icons too"),
        line(
            "a9",
            9,
            Speaker::Agent,
            "Done: the sidebar shipped with icons and the checks passed.",
        ),
    ]
}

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
        "outcome": {"value": "done", "statement": "The quieter sidebar shipped with icons.", "line": "e2", "quote": "shipped with icons", "cites": ["c2.s1"]},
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
    let last = last();
    let (_, ids) = input(&noted, &last);
    let topics = serde_json::json!([
        {"phrase": "dashboard sidebar icons", "cites": ["c2.s1"]},
        {"phrase": "quiet interface design", "cites": ["c1.s2"]}
    ]);
    let written = check(draft(&["c1.s1", "c1.s2"], &topics), &ids, &noted, &last).unwrap();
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
    // The outcome is cited at the ending's line, with its words there.
    let outcome = &written.facts[1];
    assert_eq!(
        (outcome.message_id.as_str(), outcome.quote.as_str()),
        ("a9", "shipped with icons")
    );
    assert_eq!(outcome.sources, ["p5#0"]);
    assert_eq!(
        check_chain(&written.facts, &stored, &Dialogue::of(&last)).len(),
        0
    );
    // Kept without the ending it was cited in, it is refused.
    let unshown = check_chain(&written.facts, &stored, &Dialogue::default());
    assert_eq!(unshown.len(), 1, "{unshown:?}");
    // The summary is cited sentence by sentence.
    assert_eq!(written.summary[1].sources, ["p5#0"]);
    assert_eq!(check_summary(&written.summary, &stored).len(), 0);

    // A goal resting only on the agent's words, an id never given and a
    // one-word topic are refused.
    let agent = check(draft(&["c1.s1"], &topics), &ids, &noted, &last).unwrap_err();
    assert!(
        agent.contains("goal.cites: cite first an item with by person or prompt that says what was asked, such as c1.s2, c2.k1."),
        "{agent}"
    );
    let unknown = check(draft(&["c9.s1"], &topics), &ids, &noted, &last).unwrap_err();
    assert!(unknown.contains("c9.s1"), "{unknown}");
    let vague = serde_json::json!([
        {"phrase": "coding", "cites": ["c2.s1"]},
        {"phrase": "Bug fixing and code changes", "cites": ["c2.s1"]},
        {"phrase": "agent role instructions", "cites": ["c1.s2"]}
    ]);
    let vague = check(draft(&["c1.s2"], &vague), &ids, &noted, &last).unwrap_err();
    // The one-word phrase is left out, as two others remain.
    assert!(!vague.contains("2 to 6 words"), "{vague}");
    let short = serde_json::json!([
        {"phrase": "coding", "cites": ["c2.s1"]},
        {"phrase": "dashboard sidebar icons", "cites": ["c2.s1"]}
    ]);
    let short = check(draft(&["c1.s2"], &short), &ids, &noted, &last).unwrap_err();
    assert!(short.contains("2 to 6 words"), "{short}");
    assert!(
        vague.contains("topics[1].phrase: name the subject"),
        "{vague}"
    );
    assert!(
        vague.contains("topics[2].phrase: name the subject"),
        "{vague}"
    );
    // A summary sentence may rest on the friction or choice it states; one
    // resting on nothing known is refused.
    let mut cited = draft(&["c1.s1", "c1.s2"], &topics);
    cited.summary[0].statement = "The first layout of the sidebar was undone.".into();
    cited.summary[0].cites = vec!["c1.f1".to_owned()];
    cited.summary[1].cites = vec!["c2.k1".to_owned(), "c2.s1".to_owned()];
    let cited = check(cited, &ids, &noted, &last).unwrap();
    assert_eq!(cited.summary.len(), 2);
    assert_eq!(cited.summary[0].sources, ["p1#2"]);
    assert_eq!(cited.summary[1].sources, ["p5#1", "p5#0"]);
    assert_eq!(check_summary(&cited.summary, &stored).len(), 0);
    let mut uncited = draft(&["c1.s1", "c1.s2"], &topics);
    uncited.summary[1].cites = vec!["c7.s1".to_owned()];
    let uncited = check(uncited, &ids, &noted, &last).unwrap_err();
    assert!(uncited.contains("summary[1].cites: c7.s1"), "{uncited}");
}

#[test]
fn an_outcome_at_an_ending_line_rests_on_the_items_that_show_it() {
    let stored = notes();
    let noted: Vec<(usize, &ChapterNote)> =
        stored.iter().enumerate().map(|(i, n)| (i + 1, n)).collect();
    let last = last();
    let (_, ids) = input(&noted, &last);
    let topics = serde_json::json!([
        {"phrase": "dashboard sidebar icons", "cites": ["c1.s1", "c2.s1"]},
        {"phrase": "quiet interface design", "cites": ["c1.s2"]}
    ]);
    // Citing nothing, or only the request, it rests on the item citing its
    // line; an ending ref among its cites is read as its line.
    let mut bare = draft(&["c1.s2"], &topics);
    bare.outcome.cites = vec!["c1.s2".into(), "e2".into()];
    bare.outcome.line = String::new();
    let written = check(bare, &ids, &noted, &last).unwrap();
    let outcome = &written.facts[1];
    assert_eq!(outcome.message_id, "a9");
    assert_eq!(outcome.sources, ["p5#0"]);
    assert_eq!(
        check_chain(&written.facts, &stored, &Dialogue::of(&last)).len(),
        0
    );
    // The topic is cited at the item whose words show it.
    let topic = written
        .facts
        .iter()
        .find(|fact| fact.claim.facet() == "topic")
        .unwrap();
    assert_eq!(topic.sources, ["p5#0", "p1#0"]);
    assert_eq!(topic.message_id, "a9");
    // Words of another ending line are read there; an overlong summary
    // loses its middle sentences, and an overlong statement its last.
    let mut moved = draft(&["c1.s2"], &topics);
    moved.outcome.line = "e2".into();
    moved.outcome.quote = "ship the icons too".into();
    moved.goal.statement = format!(
        "The person set out to make the sidebar quieter. {}",
        "They also wanted many other things changed at once ".repeat(4)
    );
    let filler = "The agent reworked the sidebar layout again with care and checked it.";
    moved.summary = vec![
        serde_json::from_value(serde_json::json!({"statement": format!("The person asked for a quieter dashboard sidebar. {filler} {filler}"), "cites": ["c1.s2"]})).unwrap(),
        serde_json::from_value(serde_json::json!({"statement": format!("{filler} {filler} {filler}"), "cites": ["c1.s1"]})).unwrap(),
        serde_json::from_value(serde_json::json!({"statement": format!("{filler} {filler} {filler}"), "cites": ["c1.s1"]})).unwrap(),
        serde_json::from_value(serde_json::json!({"statement": "The quieter sidebar shipped with icons.", "cites": ["c2.s1"]})).unwrap(),
    ];
    let written = check(moved, &ids, &noted, &last).unwrap();
    assert_eq!(written.facts[1].message_id, "p8");
    assert_eq!(
        written.facts[0].statement,
        "The person set out to make the sidebar quieter."
    );
    assert_eq!(written.summary.len(), 3);
    assert_eq!(
        written.summary[2].statement,
        "The quieter sidebar shipped with icons."
    );
}

#[test]
fn an_outcome_and_topics_may_rest_on_any_item_and_an_outcome_not_on_the_request() {
    let stored = notes();
    let noted: Vec<(usize, &ChapterNote)> =
        stored.iter().enumerate().map(|(i, n)| (i + 1, n)).collect();
    let last = last();
    let (text, ids) = input(&noted, &last);
    // The chat pass sees each item's quote, and the ending's lines.
    assert!(text.contains("\"quote\":\"icons please\""), "{text}");
    assert!(text.contains("\"ref\":\"e2\""), "{text}");
    let topics = serde_json::json!([
        {"phrase": "dashboard sidebar icons", "cites": ["c2.k1"]},
        {"phrase": "sidebar layout rework", "cites": ["c1.f1", "c1.s2"]}
    ]);
    let mut drafted = draft(&["c1.s2"], &topics);
    // An outcome shown in a note item rests first on it.
    drafted.outcome.line = "c1.f1".into();
    drafted.outcome.cites = vec!["c2.s1".into(), "c1.f1".into()];
    // A friction id given twice is kept once.
    drafted.friction = vec!["c1.f1".into(), "c1.f1".into()];
    drafted.summary[0].statement = "  The person asked for a quieter\ndashboard sidebar. ".into();
    let written = check(drafted, &ids, &noted, &last).unwrap();
    let outcome = &written.facts[1];
    assert_eq!(outcome.sources, ["p1#2", "p5#0"]);
    assert_eq!(
        (outcome.message_id.as_str(), outcome.quote.as_str()),
        ("a2", "undone")
    );
    assert_eq!(
        written
            .facts
            .iter()
            .filter(|fact| fact.claim.facet() == "friction")
            .count(),
        1
    );
    assert_eq!(
        written.summary[0].statement,
        "The person asked for a quieter dashboard sidebar."
    );
    assert_eq!(
        check_chain(&written.facts, &stored, &Dialogue::default()).len(),
        0
    );

    // A sentence cut off and an outcome
    // cited at the request, words not in the ending's line and an id left
    // in a statement are named; a sentence id given as friction is left out.
    let mut cut = draft(&["c1.s2"], &topics);
    cut.outcome.statement = "The quieter sidebar shipped with icons and the".into();
    cut.friction = vec!["c1.s1".into()];
    cut.outcome.line = "c1.s2".into();
    cut.summary[1].statement = "The sidebar shipped (c2.s1).".into();
    let problems = check(cut, &ids, &noted, &last).unwrap_err();
    assert!(
        problems.contains("outcome.line: c1.s2 is the request"),
        "{problems}"
    );
    assert!(
        problems.contains("summary[1].statement: write the sentence alone"),
        "{problems}"
    );
    assert!(
        problems.contains("outcome.statement: write a whole sentence"),
        "{problems}"
    );
    assert!(!problems.contains("friction[0]"), "{problems}");
    let mut unquoted = draft(&["c1.s2"], &topics);
    unquoted.outcome.quote = "the sidebar was abandoned".into();
    let unquoted_problems = check(unquoted, &ids, &noted, &last).unwrap_err();
    assert!(
        unquoted_problems.contains("facts[1].quote"),
        "{unquoted_problems}"
    );
}

#[test]
fn ending_refs_in_a_summary_stand_for_the_items_citing_their_lines() {
    let stored = notes();
    let noted: Vec<(usize, &ChapterNote)> =
        stored.iter().enumerate().map(|(i, n)| (i + 1, n)).collect();
    let last = last();
    let (_, ids) = input(&noted, &last);
    let topics = serde_json::json!([
        {"phrase": "dashboard sidebar icons", "cites": ["c2.s1"]},
        {"phrase": "quiet interface design", "cites": ["c1.s2"]}
    ]);
    let mut drafted = draft(&["c1.s2"], &topics);
    drafted.summary = vec![
        serde_json::from_value(serde_json::json!({"statement": "The person asked for a quieter dashboard sidebar.", "cites": ["c1.s2", "e2"]})).unwrap(),
        // e1 is cited by no item: this sentence rests on nothing and goes.
        serde_json::from_value(serde_json::json!({"statement": "The person asked for the icons as well.", "cites": ["e1"]})).unwrap(),
        // The last rests on the outcome's items when its refs leave nothing.
        serde_json::from_value(serde_json::json!({"statement": "The quieter sidebar shipped with icons.", "cites": ["e1"]})).unwrap(),
    ];
    let written = check(drafted, &ids, &noted, &last).unwrap();
    assert_eq!(written.summary.len(), 2);
    assert_eq!(written.summary[0].sources, ["p1#1", "p5#0"]);
    assert_eq!(written.summary[1].sources, written.facts[1].sources);
    assert_eq!(check_summary(&written.summary, &stored).len(), 0);
}

#[test]
fn an_outcome_quote_is_found_in_its_item_or_by_the_run_its_line_holds() {
    let stored = notes();
    let noted: Vec<(usize, &ChapterNote)> =
        stored.iter().enumerate().map(|(i, n)| (i + 1, n)).collect();
    let last = last();
    let (_, ids) = input(&noted, &last);
    let topics = serde_json::json!([
        {"phrase": "dashboard sidebar icons", "cites": ["c2.s1"]},
        {"phrase": "quiet interface design", "cites": ["c1.s2"]}
    ]);
    // Words of a note item's quote, though an ending line is named: the
    // outcome rests on that item.
    let mut itemised = draft(&["c1.s2"], &topics);
    itemised.outcome.quote = "icons please".into();
    let written = check(itemised, &ids, &noted, &last).unwrap();
    let outcome = &written.facts[1];
    assert_eq!(
        (outcome.message_id.as_str(), outcome.quote.as_str()),
        ("p5", "icons please")
    );
    assert_eq!(outcome.sources[0], "p5#1");
    assert_eq!(
        check_chain(&written.facts, &stored, &Dialogue::of(&last)).len(),
        0
    );
    // A word slipped into a long quote: the run the line holds is kept.
    let mut slipped = draft(&["c1.s2"], &topics);
    slipped.outcome.quote =
        "Done: the sidebar shipped with icons and all the checks passed.".into();
    let written = check(slipped, &ids, &noted, &last).unwrap();
    assert_eq!(
        (
            written.facts[1].message_id.as_str(),
            written.facts[1].quote.as_str()
        ),
        ("a9", "Done: the sidebar shipped with icons and")
    );
}

#[test]
fn statements_in_another_language_or_naming_a_gender_are_corrected() {
    let stored = notes();
    let noted: Vec<(usize, &ChapterNote)> =
        stored.iter().enumerate().map(|(i, n)| (i + 1, n)).collect();
    let last = last();
    let (_, ids) = input(&noted, &last);
    let topics = serde_json::json!([
        {"phrase": "dashboard sidebar icons", "cites": ["c2.s1"]},
        {"phrase": "quiet interface design", "cites": ["c1.s2"]}
    ]);
    // A translation after a fullwidth comma is cut off, and a missing full
    // stop is added.
    let mut translated = draft(&["c1.s2"], &topics);
    translated.summary[1].statement =
        "The quieter sidebar shipped with icons\u{ff0c}\u{5e26}\u{56fe}\u{6807}\u{7684}\u{4fa7}\u{8fb9}\u{680f}\u{5df2}\u{53d1}\u{5e03}".into();
    let written = check(translated, &ids, &noted, &last).unwrap();
    assert_eq!(
        written.summary[1].statement,
        "The quieter sidebar shipped with icons."
    );
    // Anyone's gender, and a title in another language, are named.
    let mut gendered = draft(&["c1.s2"], &topics);
    gendered.goal.statement = "She set out to make the sidebar quieter.".into();
    gendered.chapters[0].title = "\u{5b89}\u{9759}\u{7684}\u{4fa7}\u{8fb9}\u{680f}".into();
    let problems = check(gendered, &ids, &noted, &last).unwrap_err();
    assert!(
        problems.contains("goal.statement: call the person \"the person\""),
        "{problems}"
    );
    assert!(
        problems.contains("chapters[1].title: write it in English alone"),
        "{problems}"
    );
}

#[test]
fn an_outcome_stated_as_its_bare_value_takes_the_summarys_last_sentence() {
    let stored = notes();
    let noted: Vec<(usize, &ChapterNote)> =
        stored.iter().enumerate().map(|(i, n)| (i + 1, n)).collect();
    let last = last();
    let (_, ids) = input(&noted, &last);
    let topics = serde_json::json!([
        {"phrase": "dashboard sidebar icons", "cites": ["c2.s1"]},
        {"phrase": "quiet interface design", "cites": ["c1.s2"]}
    ]);
    let mut bare = draft(&["c1.s2"], &topics);
    bare.outcome.statement = "Done.".into();
    let written = check(bare, &ids, &noted, &last).unwrap();
    assert_eq!(
        written.facts[1].statement,
        "The quieter sidebar shipped with icons."
    );
}

#[test]
fn a_topic_repeating_anothers_subject_is_left_out_while_two_remain() {
    let stored = notes();
    let noted: Vec<(usize, &ChapterNote)> =
        stored.iter().enumerate().map(|(i, n)| (i + 1, n)).collect();
    let last = last();
    let (_, ids) = input(&noted, &last);
    let three = serde_json::json!([
        {"phrase": "dashboard sidebar icons", "cites": ["c2.s1"]},
        {"phrase": "sidebar icons", "cites": ["c2.s1"]},
        {"phrase": "quiet interface design", "cites": ["c1.s2"]}
    ]);
    let written = check(draft(&["c1.s2"], &three), &ids, &noted, &last).unwrap();
    let phrases: Vec<&str> = written
        .facts
        .iter()
        .filter(|fact| fact.claim.facet() == "topic")
        .map(|fact| fact.statement.as_str())
        .collect();
    assert_eq!(
        phrases,
        ["dashboard sidebar icons", "quiet interface design"]
    );
    let two = serde_json::json!([
        {"phrase": "dashboard sidebar icons", "cites": ["c2.s1"]},
        {"phrase": "sidebar icons", "cites": ["c2.s1"]}
    ]);
    let problems = check(draft(&["c1.s2"], &two), &ids, &noted, &last).unwrap_err();
    assert!(
        problems.contains("topics[1].phrase: it names the subject of topics[0]"),
        "{problems}"
    );
}
