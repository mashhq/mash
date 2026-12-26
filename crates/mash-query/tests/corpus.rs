//! End-to-end runs over a synthetic known-content corpus: each query is
//! validated, then applied to every document with `matches_reference`,
//! exactly as the search backends compose the crate. Expected result sets
//! are pinned per query.

use mash_query::{Error, matches_reference, validate};

/// (id, content) — synthetic documents; no real corpus text.
const DOCUMENTS: &[(&str, &str)] = &[
    (
        "d1",
        "Release notes: PR 180 fixed the joint index rebuild for the shared search backend.",
    ),
    (
        "d2",
        "The issue 42 discussion covered cache invalidation in the dashboard shell.",
    ),
    (
        "d3",
        "Deploy log: build abc123 shipped with the new reader enabled.",
    ),
    (
        "d4",
        "See https://github.com/acme/widgets/pull/180 for the fix.",
    ),
    (
        "d5",
        "Mirror at https://git.example:8443/acme/widgets/pull/180 tracks upstream.",
    ),
    ("d6", "PR 1800 was reverted; it broke the export pipeline."),
    ("d7", "Notes on issue 180: triage moved it to the backlog."),
    (
        "d8",
        "The joint pain index was discussed by the clinic group.",
    ),
    (
        "d9",
        "Configuration abc123 and def456 both appear in the rollout checklist.",
    ),
    ("d10", "Water the plants on Tuesday."),
    (
        "d11",
        "Read https://github.com/acme/widgets/issues/42 for the cache report.",
    ),
    (
        "d12",
        "Standalone token zzz999 appears in the audit sample.",
    ),
];

fn run(query: &str) -> Vec<&'static str> {
    validate(query).unwrap_or_else(|error| panic!("query {query:?} should validate: {error}"));
    DOCUMENTS
        .iter()
        .filter(|(_, content)| matches_reference(content, query))
        .map(|(id, _)| *id)
        .collect()
}

#[test]
fn corpus_reference_queries() {
    assert_eq!(run("PR 180"), ["d1", "d4", "d5"]);
    assert_eq!(run("issue 42"), ["d2", "d11"]);
    assert_eq!(run("PR 42"), Vec::<&str>::new());
    assert_eq!(run("https://github.com/acme/widgets/pull/180"), ["d4"]);
}

#[test]
fn corpus_phrase_and_identifier_queries() {
    assert_eq!(run("\"joint index\""), ["d1"]);
    assert_eq!(run("abc123"), ["d3", "d9"]);
    assert_eq!(run("abc123 def456"), ["d9"]);
    assert_eq!(run("zzz999"), ["d12"]);
    assert_eq!(run("PR 180 \"joint index\""), ["d1"]);
}

#[test]
fn corpus_unconstrained_query_matches_everything() {
    // A free-text query carries no reference, phrase or identifier
    // constraint, so the constraint engine passes every document; ranking
    // is the backends' job, not this crate's.
    let all: Vec<&str> = DOCUMENTS.iter().map(|(id, _)| *id).collect();
    assert_eq!(run("shared index"), all);
}

#[test]
fn corpus_queries_are_validated_before_matching() {
    assert_eq!(validate("the and of"), Err(Error::CommonWords));
    assert_eq!(validate("日本語の検索"), Err(Error::UnsupportedScript));
}
