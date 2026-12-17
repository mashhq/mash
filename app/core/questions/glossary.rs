//! The planner's glossary: the person's words mapped to the steps and
//! fields that hold them, and short descriptions of each step that a
//! test keeps in step with the step set. A fixed map, not learned.
use std::fmt::Write as _;

/// Words a person uses, and where Mash keeps what they mean.
pub(super) const TERMS: &[(&str, &str)] = &[
    (
        "stuck, blocked, held up, went wrong, frustrating, kept failing",
        "friction: facts facet friction (each a stored claim citing a message), grouped with group_and_name; chapter notes of kind friction",
    ),
    (
        "stack, tech, technology, library, framework, language, database, tooling",
        "technology choices: tally facet choice value technology (counted by subject), and programs run: measure on tool_calls grouped by program",
    ),
    (
        "design, look, style, UI, colour, layout, typography, icons",
        "design choices: tally or facts facet choice value design; notes of kind choice",
    ),
    (
        "process, workflow, routine, release, checklist, steps, habit",
        "process choices: facts facet choice value process; for steps in order, notes then sequence with anchor words",
    ),
    (
        "time, hours, how long, busy, effort",
        "measure: sessions active_minutes (first to last message) or busy_minutes (tools running); both stand in for effort, so say so in proxy",
    ),
    (
        "tests, testing, CI, builds",
        "measure on tool_calls: sum duration_ms grouped by program, filtered to test programs; a proxy for time on tests",
    ),
    (
        "how often, how many, share, percentage, most, usually",
        "counts only: measure, tally or topics; never from read_search. Over chats with no notes, read_search with sample true reports a share with its interval",
    ),
    (
        "worked on, about, topics, themes, focus",
        "topics (counted), summaries, facts facet goal",
    ),
    (
        "decided, decision, prefer, preference, rule, convention",
        "memory records the person saved, then facts facet choice",
    ),
    (
        "files, issues, pull requests, PRs, commits, links",
        "references counted by key",
    ),
    (
        "this project, this repo, here",
        "slots.projects with the project's name; the scope may already hold it",
    ),
    (
        "last week, this month, yesterday, in March",
        "slots.since and slots.until as days",
    ),
    (
        "best, going well, productive, a good month",
        "clarify: offer readings history counts (facts facet outcome, activity measures, friction), never a score",
    ),
    (
        "name, exact words, which host, first mentioned, what did I say",
        "a detail said in a chat: find the chats (notes, summaries, topics), then read_chats chats_from them; notes alone do not hold it",
    ),
    (
        "other people, my team, compared to others, am I good",
        "unanswerable: history records one person's own work and Mash never scores or compares people",
    ),
];

/// What each step is for, as the planner reads it.
pub(super) const STEPS: &[(&str, &str)] = &[
    (
        "memory",
        "rung 0: saved memory records holding any of the words; the person's own decisions and preferences",
    ),
    (
        "measure",
        "rung 1: catalogue measures or aggregates of a grain, grouped and filtered by its fields; every number in an answer comes from here or another count",
    ),
    (
        "facts",
        "rung 1: stored claims (goal, outcome, friction, choice, topic), each citing a message",
    ),
    (
        "tally",
        "rung 1: stored claims counted by subject (a technology, a design rule, a goal category; a choice under its merged canonical subject, a topic phrase under its topic), with cited examples of the largest groups; start here for tendencies",
    ),
    (
        "notes",
        "rung 1: chapter notes in each chat's order: summary sentences, friction, choices",
    ),
    ("summaries", "rung 1: whole-chat summaries"),
    (
        "topics",
        "rung 1: the topics of the history's topic hierarchy the words match (by name, description or phrase; with no words, the top topics), at every level, and how many chats each covers, with cited topic phrases",
    ),
    (
        "references",
        "rung 1: files, issues, pull requests, commits and links counted by key",
    ),
    (
        "sql",
        "rung 1b: a SELECT over the analytical views (describe_analytics) for what no typed step expresses; shown to the person and logged as a gap; prefer not_modelled when unsure",
    ),
    (
        "filter_chats",
        "rung 2: the chats in all, or any, of earlier steps",
    ),
    (
        "group_and_name",
        "rung 2: similar phrases an earlier step found, grouped and named by shared words",
    ),
    (
        "sequence",
        "rung 2: steps that recur in order across chats, before whatever matches the anchor words",
    ),
    (
        "extract",
        "rung 3: a model extracts cited claims about a focus from earlier steps' items (notes, facts, tallies, topics, references, groups), group by group; the answer combines only these. Only for many free-text items that must be read; never after memory, choice facts, a tally or a sequence that already state the answer",
    ),
    (
        "read_chats",
        "rung 4, the default for reading chats: a model reads every chapter of up to 12 chats, those an earlier step pinned down or else search's first for the question and subqueries, after the person approves the budget",
    ),
    (
        "read_search",
        "rung 4, only when the answer may lie outside the chats search finds first: a budgeted search over chapters seeded by search, notes and topics, a cheap relevance test over notes, and reading of those that pass; finds what happened, never how often; sample true tests a random sample and reports a share",
    ),
    ("unrecorded", "rung 5: something history does not record"),
];

/// The glossary as the planner reads it.
pub(super) fn text() -> String {
    let mut out = String::from("Terms:\n");
    for (said, meant) in TERMS {
        let _ = writeln!(out, "- {said}: {meant}");
    }
    out.push_str("Steps:\n");
    for (step, about) in STEPS {
        let _ = writeln!(out, "- {step}: {about}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_is_described_once_and_the_schema_offers_exactly_those() {
        let schema =
            serde_json::to_string(&crate::model::schema::strict_for::<super::super::plan::Plan>())
                .unwrap();
        let mut names: Vec<&str> = STEPS.iter().map(|(name, _)| *name).collect();
        for name in &names {
            assert!(
                schema.contains(&format!("\"{name}\"")),
                "{name} is not a step the plan offers"
            );
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), STEPS.len());
        assert_eq!(STEPS.len(), 16);
    }
}
