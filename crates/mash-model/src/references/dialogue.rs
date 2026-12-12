use super::{Kind, Relation, extract::Sink, sha};
use regex::Regex;
use std::sync::LazyLock;

static URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"https?://github\.com/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+/(?:pull|issues)/[1-9][0-9]*\b",
    )
    .expect("constant regex")
});
static COMMIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:commit(?:ted)?(?: as)?|landed as)\s+`?([0-9a-f]{7,40})\b")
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

pub(super) fn extract(text: &str, sink: &mut Sink<'_>) {
    urls(text, Relation::Mentioned, None, sink);
    for found in COMMIT.captures_iter(text) {
        let key = &found[1];
        if sha(key) {
            sink.local(Kind::Commit, &key.to_ascii_lowercase(), Relation::Mentioned);
        }
    }
    // Bare numbers and bare backtick hex runs are intentionally ambiguous.
}
