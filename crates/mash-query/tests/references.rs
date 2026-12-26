//! Integration tests for reference extraction and literal matching:
//! `has_reference` and `matches_reference`, the constraint engine the search
//! backends apply to candidate documents.

use mash_query::{has_reference, matches_reference};

#[test]
fn reference_word_forms_are_recognised() {
    for query in [
        "PR 180",
        "pr 180",
        "Pr 180",
        "issue 42",
        "issues 42",
        "Issue 42",
        "pull 7",
        "pull request 99",
        "Pull Request 99",
        "PR180",
        "pr180",
        "Pr180",
        "see PR 180 for details",
        "fixed in PR #180",
        "the issue 42 discussion",
        // Tokenisation splits on punctuation, so these carry the pair too.
        "PR-180",
        "PR #180",
    ] {
        assert!(has_reference(query), "{query:?}");
    }
}

#[test]
fn non_references_are_not_references() {
    for query in [
        "",
        "180",
        "PR",
        "issue",
        "PR abc",
        "pull request",
        "pull requests 12",
        "issue of 42",
        "P180",
        "xPR180",
        "a PR180x mention",
        "180 PR",
        "request 99",
        "pull 7x",
        "shared index",
    ] {
        assert!(!has_reference(query), "{query:?}");
    }
}

#[test]
fn reference_numbers_must_match_exactly_and_by_kind() {
    assert!(matches_reference("review PR 180", "PR 180"));
    assert!(!matches_reference("review PR 183", "PR 180"));
    assert!(!matches_reference("review PR 1800", "PR 180"));
    // Leading zeros are a different reference: numbers compare as written.
    assert!(!matches_reference("review PR 0180", "PR 180"));
    assert!(!matches_reference("review PR 180", "PR 0180"));
    // Kind is part of the reference.
    assert!(!matches_reference("review issue 180", "PR 180"));
    assert!(!matches_reference("review PR 180", "issue 180"));
}

#[test]
fn reference_spellings_are_equivalent() {
    for content in [
        "PR 180",
        "pr 180",
        "pull request 180",
        "PR180",
        "fixed in PR #180",
    ] {
        assert!(matches_reference(content, "PR 180"), "{content:?}");
    }
    for query in ["PR 180", "pull 180", "pull request 180", "PR180"] {
        assert!(matches_reference("review PR 180", query), "{query:?}");
    }
    assert!(matches_reference("filed as issues 42", "issue 42"));
    assert!(matches_reference("filed as issue 42", "issues 42"));
}

#[test]
fn every_reference_in_the_query_is_required() {
    assert!(matches_reference("PR 180 and issue 42", "PR 180 issue 42"));
    assert!(!matches_reference("only PR 180 here", "PR 180 issue 42"));
    assert!(matches_reference("PR 180 and issue 42", "issue 42"));
    assert!(!matches_reference("PR 180 and issue 42", "PR 42"));
}

#[test]
fn scoped_urls_pin_host_repository_kind_and_number() {
    let query = "https://github.com/acme/widgets/pull/180";
    assert!(matches_reference(
        "see https://github.com/acme/widgets/pull/180",
        query
    ));
    assert!(matches_reference(
        "See [the fix](https://github.com/acme/widgets/pull/180) please.",
        query
    ));
    assert!(matches_reference(
        "landed: https://github.com/acme/widgets/pull/180/files",
        query
    ));
    for content in [
        "see https://github.com/acme/other/pull/180",
        "see https://github.com/acme/widgets/issues/180",
        "see https://git.example/acme/widgets/pull/180",
        "see https://github.com/acme/widgets/pull/181",
        // A bare number mention does not satisfy a fully scoped query.
        "review PR 180",
    ] {
        assert!(!matches_reference(content, query), "{content:?}");
    }
}

#[test]
fn scoped_urls_normalise_github_case_but_not_other_hosts() {
    let query = "https://github.com/acme/widgets/pull/180";
    assert!(matches_reference(
        "see https://GITHUB.com/Acme/Widgets/pull/180",
        query
    ));
    let self_hosted = "https://git.example/Acme/Widgets/pull/180";
    assert!(matches_reference(
        "see https://git.example/Acme/Widgets/pull/180",
        self_hosted
    ));
    assert!(!matches_reference(
        "see https://git.example/acme/widgets/pull/180",
        self_hosted
    ));
}

#[test]
fn scoped_urls_include_the_port() {
    let query = "https://git.example:8443/acme/widgets/pull/180";
    assert!(matches_reference(
        "see https://git.example:8443/acme/widgets/pull/180",
        query
    ));
    assert!(!matches_reference(
        "see https://git.example/acme/widgets/pull/180",
        query
    ));
    assert!(!matches_reference(
        "see https://git.example:9443/acme/widgets/pull/180",
        query
    ));
}

#[test]
fn scoped_url_tokens_survive_prose_punctuation() {
    let query = "https://github.com/acme/widgets/pull/180";
    assert!(matches_reference(
        "(https://github.com/acme/widgets/pull/180).",
        query
    ));
    assert!(matches_reference(
        "landed in https://github.com/acme/widgets/pull/180, thanks",
        query
    ));
}

#[test]
fn repositories_named_like_routes_still_parse() {
    for repo in ["pull", "issues"] {
        let query = format!("https://github.com/acme/{repo}/pull/180");
        assert!(matches_reference(&query, &query), "{query}");
        assert!(
            !matches_reference("https://github.com/acme/other/pull/180", &query),
            "{query}"
        );
    }
}

#[test]
fn non_http_urls_fall_back_to_number_scope() {
    // Only http(s) URLs scope a reference; another scheme leaves the plain
    // number rule in charge.
    assert!(matches_reference(
        "review PR 180",
        "ftp://github.com/acme/widgets/pull/180"
    ));
    // …and a plain number query keeps its broad scope over URL content.
    assert!(matches_reference(
        "see https://github.com/acme/widgets/pull/180",
        "PR 180"
    ));
}

#[test]
fn quoted_phrases_must_appear_contiguously() {
    assert!(matches_reference(
        "Maintain one JOINT-index for the group",
        "\"joint index\""
    ));
    assert!(!matches_reference(
        "joint pain and body mass index",
        "\"joint index\""
    ));
    assert!(!matches_reference("index of the joint", "\"joint index\""));
    // Tokenisation, not raw substring: punctuation and newlines do not
    // break a phrase.
    assert!(matches_reference(
        "the joint\nindex, rebuilt",
        "\"joint index\""
    ));
    // A one-word phrase is a term-exact requirement.
    assert!(matches_reference("the index rebuilt", "\"index\""));
    assert!(!matches_reference("the indexes rebuilt", "\"index\""));
}

#[test]
fn all_quoted_phrases_are_required() {
    assert!(!matches_reference(
        "one joint index",
        "\"joint index\" \"node group\""
    ));
    assert!(matches_reference(
        "one joint index per node group",
        "\"joint index\" \"node group\""
    ));
    // Empty quotes carry no phrase.
    assert!(matches_reference("anything at all", "\"\""));
    // An unterminated quote still yields its phrase.
    assert!(matches_reference(
        "one joint index here",
        "say \"joint index"
    ));
    assert!(!matches_reference(
        "one index joint here",
        "say \"joint index"
    ));
}

#[test]
fn single_token_identifiers_must_appear_verbatim_as_terms() {
    assert!(matches_reference("the abc123 rollout", "abc123"));
    assert!(matches_reference("ABC123 deployed", "abc123"));
    assert!(matches_reference("id=abc123; done", "abc123"));
    assert!(!matches_reference("the abc1234 rollout", "abc123"));
    assert!(!matches_reference("the xabc123 rollout", "abc123"));
    assert!(matches_reference("abc123 and def456", "abc123 def456"));
    assert!(!matches_reference("abc123 only", "abc123 def456"));
}

#[test]
fn identifier_rule_edges() {
    // Too short to identify anything.
    assert!(matches_reference("unrelated content", "a1"));
    // Long enough, with both letters and digits: a real constraint.
    assert!(!matches_reference("unrelated content", "a1b"));
    // Hyphenated tokens split into words, none of which is an identifier:
    // a hyphenated query therefore imposes no identifier constraint.
    assert!(matches_reference("unrelated content", "voyage-code-4"));
    assert!(matches_reference(
        "configure voyage-code-4",
        "voyage-code-4"
    ));
    // Tokens starting with "pr" belong to the reference rule, not this one:
    // "pro123" is neither a reference nor an identifier constraint.
    assert!(matches_reference("unrelated content", "pro123"));
    // Non-ASCII tokens are outside the identifier rule.
    assert!(matches_reference("unrelated content", "café2"));
}

#[test]
fn a_query_without_constraints_matches_anything() {
    // matches_reference only enforces the constraints a query carries;
    // callers gate free-text queries with validate()/has_terms() first.
    assert!(matches_reference(
        "any content at all",
        "shared index performance"
    ));
    assert!(matches_reference("", "shared index performance"));
    assert!(matches_reference("any content at all", ""));
}

#[test]
fn constraint_kinds_compose() {
    let query = "PR 180 \"joint index\" abc123";
    assert!(matches_reference(
        "PR 180 rebuilt the joint index for abc123",
        query
    ));
    assert!(!matches_reference(
        "PR 181 rebuilt the joint index for abc123",
        query
    ));
    assert!(!matches_reference(
        "PR 180 rebuilt the index joint for abc123",
        query
    ));
    assert!(!matches_reference(
        "PR 180 rebuilt the joint index for abc124",
        query
    ));
}
