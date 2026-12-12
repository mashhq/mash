//! Made-up pairs of the kinds a person's memory holds: ones that contradict,
//! ones that agree in other words, ones that only add to each other, and
//! unrelated ones. The PostgreSQL tests check the same rule on the stored
//! full-text key.
use super::{Words, may_conflict};

/// The words PostgreSQL's `simple` configuration makes of a statement once
/// punctuation is split, near enough for these sentences.
fn words(statement: &str) -> Words {
    Words::new(
        statement
            .split(|character: char| !character.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase),
    )
}

fn flagged(left: &str, right: &str) -> Option<u32> {
    let forward = may_conflict(&words(left), &words(right));
    assert_eq!(
        forward,
        may_conflict(&words(right), &words(left)),
        "{left} / {right}"
    );
    forward
}

#[test]
fn contradictions_about_one_subject_are_flagged() {
    for (left, right) in [
        (
            "Use tabs for indentation in the dashboard",
            "Use spaces for indentation in the dashboard",
        ),
        (
            "The dev API listens on port 8790",
            "The dev API listens on port 8791",
        ),
        (
            "Squash merge pull requests into main",
            "Never squash merge pull requests into main",
        ),
        (
            "Run the Rust tests with cargo nextest",
            "Run the Rust tests with cargo test",
        ),
        (
            "Deploy the dev fleet after every pushed change",
            "Don't deploy the dev fleet after every pushed change",
        ),
        (
            "Prefer pnpm for the dashboard packages",
            "Prefer npm for the dashboard packages",
        ),
        (
            "Answer in British English spelling",
            "Answer in American English spelling",
        ),
        ("Use a light theme", "Never use a light theme"),
    ] {
        assert!(flagged(left, right).is_some(), "{left} / {right}");
    }
}

#[test]
fn agreements_restatements_and_unrelated_records_are_not() {
    for (left, right) in [
        // The same words in another order: a duplicate, not a conflict.
        ("Use pnpm for the dashboard", "For the dashboard, use pnpm"),
        // One adds to the other.
        (
            "Use pnpm for the dashboard",
            "Use pnpm for the dashboard and the website",
        ),
        (
            "Run the Rust tests with just iterate",
            "Run the Rust tests through just iterate --package",
        ),
        // Agreement in other words.
        (
            "Keep handwritten files under 500 lines",
            "Handwritten production files stay under 500 lines",
        ),
        (
            "Deploy the dev fleet after every pushed change",
            "Redeploy the fleet once each change is pushed",
        ),
        (
            "Never push directly to main",
            "Do not push to main directly; land through the merge queue",
        ),
        // Different subjects that share a few words.
        (
            "Use tabs for indentation in Go files",
            "Use spaces for indentation in Python files",
        ),
        (
            "The dev API listens on port 8790",
            "The dashboard preview listens on port 5173",
        ),
        (
            "Prefer pnpm for the dashboard packages",
            "Prefer uv for the Python packages",
        ),
        ("Use Qdrant for search", "Use PostgreSQL for history"),
        (
            "Answer briefly",
            "Write commit messages without model names",
        ),
    ] {
        assert_eq!(flagged(left, right), None, "{left} / {right}");
    }
}

#[test]
fn the_overlap_is_the_share_of_subject_words_both_have() {
    // dev, api, listens, port shared of six: two thirds.
    assert_eq!(
        flagged(
            "The dev API listens on port 8790",
            "The dev API listens on port 8791"
        ),
        Some(66)
    );
    // The same words but for the negation: all of them.
    assert_eq!(
        flagged(
            "Squash merge pull requests",
            "Never squash merge pull requests"
        ),
        Some(100)
    );
    // Two subject words in common is the least that names a subject.
    assert_eq!(flagged("Use pnpm", "Never use npm"), None);
    assert_eq!(flagged("Use npm", "Never use npm"), Some(100));
}
