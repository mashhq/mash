use super::{Kind, Relation, extract::Sink, sha};
use regex::Regex;
use std::sync::LazyLock;

static URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"https?://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/(?:pull|issues)/[1-9][0-9]*\b",
    )
    .expect("constant regex")
});
/// A SHA right after a word saying what happened to a commit: "committed
/// as", "pushed", "landed", "Commit:" and the like, markup allowed between.
static COMMIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:commit(?:s|ted)?|pushed|landed|merged|rebased|cherry-picked|amended)(?:\s+(?:as|at|in|to|through|onto))?\s*:?\s+[*_\[`]*([0-9a-f]{7,40})\b",
    )
    .expect("constant regex")
});
/// Further SHAs listed after one: "`abc1234`, `def5678` and `0123abc`".
static LISTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[*_\]`]*(?:\s*,\s*(?:and\s+)?|\s+and\s+)[*_\[`]*([0-9a-f]{7,40})\b")
        .expect("constant regex")
});

pub(super) fn github(text: &str) -> Option<(Kind, String, u64)> {
    let url = url::Url::parse(text).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str()? != "github.com" {
        return None;
    }
    let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
    let [owner, repo, kind, number] = parts.as_slice() else {
        return None;
    };
    let kind = match *kind {
        "pull" => Kind::PullRequest,
        "issues" => Kind::Issue,
        _ => return None,
    };
    let repository = crate::project::address(&format!("github.com/{owner}/{repo}"))?;
    let number = number.parse::<u64>().ok().filter(|n| *n > 0)?;
    Some((kind, repository, number))
}

pub(super) fn urls(text: &str, relation: Relation, expected: Option<Kind>, sink: &mut Sink<'_>) {
    for found in URL.find_iter(text) {
        if let Some((kind, repository, number)) = github(found.as_str())
            && expected.is_none_or(|expected| kind == expected)
        {
            let key = format!("{repository}#{number}");
            sink.add(kind, &repository, &key, relation);
        }
    }
}

/// English words such as "defaced" are not commits: a SHA shown in prose
/// has a digit.
fn commit(key: &str, sink: &mut Sink<'_>) {
    if sha(key) && key.bytes().any(|b| b.is_ascii_digit()) {
        sink.local(Kind::Commit, &key.to_ascii_lowercase(), Relation::Mentioned);
    }
}

pub(super) fn extract(text: &str, sink: &mut Sink<'_>) {
    urls(text, Relation::Mentioned, None, sink);
    for found in COMMIT.captures_iter(text) {
        let first = found.get(1).expect("constant group");
        commit(first.as_str(), sink);
        let mut end = first.end();
        while let Some(next) = LISTED.captures(&text[end..]) {
            let group = next.get(1).expect("constant group");
            commit(group.as_str(), sink);
            end += group.end();
        }
    }
    // Bare numbers and bare backtick hex runs are intentionally ambiguous.
}
