//! The commits a recorded command made, read from what Git printed for it.
use super::{Step, Walk};
use crate::references::{Kind, Relation, extract::Sink, files};
use regex::Regex;
use std::sync::LazyLock;

static COMMIT_RESULT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\[[^\]\r\n]+ ([0-9a-fA-F]{7,40})\] [^\r\n]+$").expect("constant regex")
});
static PUSHED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s+\+?\s?[0-9a-f]{7,40}\.{2,3}([0-9a-f]{7,40})\s+\S+ -> \S+")
        .expect("constant regex")
});
static HEAD_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^([0-9a-f]{7,40})(?: [^\r\n]*)?\r?$").expect("constant regex")
});

pub(super) fn git(words: &[Option<String>], here: Option<String>) -> Option<Step> {
    let mut directory = here;
    let mut at = 0;
    while let Some(word) = words.get(at) {
        match word.as_deref() {
            Some("-C") => {
                directory = match words.get(at + 1) {
                    Some(Some(path)) => files::absolute(path, directory.as_deref()),
                    _ => None,
                };
                at += 2;
            }
            Some("-c") => at += 2,
            Some(flag) if flag.starts_with("--git-dir") || flag.starts_with("--work-tree") => {
                directory = None;
                at += 1 + usize::from(!flag.contains('='));
            }
            Some(flag) if flag.starts_with('-') => at += 1,
            Some("commit") => return Some(Step::Commit(directory)),
            Some("cherry-pick" | "revert") => {
                return Some(Step::Printer);
            }
            Some(
                "add" | "status" | "diff" | "fetch" | "checkout" | "switch" | "restore" | "rm"
                | "mv" | "config" | "init" | "remote" | "apply" | "reset",
            ) => return None,
            Some("log" | "rev-parse") if head(&words[at..]) => {
                return Some(Step::Head(directory));
            }
            Some("push") => {
                return pushes_head(&words[at + 1..]).then_some(Step::Push(directory));
            }
            _ => return Some(Step::Lister),
        }
    }
    None
}

/// `git push`, `git push origin`, `git push -u origin HEAD[:branch]`: what
/// it sends is HEAD. A named branch may not be the one checked out.
fn pushes_head(words: &[Option<String>]) -> bool {
    let Some(words) = words
        .iter()
        .map(Option::as_deref)
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let rest: Vec<_> = words.iter().filter(|w| !w.starts_with('-')).collect();
    match rest.as_slice() {
        [] | [_] => true,
        [_, refspec] => *refspec == &"HEAD" || refspec.starts_with("HEAD:"),
        _ => false,
    }
}

/// `log` limited to one commit printed hash first, or `rev-parse HEAD`.
fn head(words: &[Option<String>]) -> bool {
    let Some(words) = words
        .iter()
        .map(Option::as_deref)
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    match words.as_slice() {
        ["rev-parse", rest @ ..] => {
            rest.contains(&"HEAD")
                && rest.iter().all(|w| {
                    matches!(*w, "HEAD" | "--short" | "--verify") || w.starts_with("--short=")
                })
        }
        ["log", rest @ ..] => {
            let mut one = false;
            let mut hash_first = false;
            let mut rest = rest.iter();
            while let Some(word) = rest.next() {
                match *word {
                    "-1" | "-n1" | "--max-count=1" => one = true,
                    "-n" => one = rest.next() == Some(&"1"),
                    "--oneline" | "--pretty=oneline" => hash_first = true,
                    "HEAD" | "--no-decorate" | "--no-color" | "--abbrev-commit" => {}
                    format
                        if [
                            "--format=",
                            "--pretty=format:",
                            "--pretty=tformat:",
                            "--format=format:",
                        ]
                        .iter()
                        .any(|p| {
                            format
                                .strip_prefix(p)
                                .is_some_and(|f| f.starts_with("%h") || f.starts_with("%H"))
                        }) =>
                    {
                        hash_first = true;
                    }
                    abbrev if abbrev.starts_with("--abbrev=") => {}
                    _ => return false,
                }
            }
            one && hash_first
        }
        _ => false,
    }
}

impl Walk {
    /// Identifiers the command's creating steps printed in its output.
    pub fn made(&self, output: &str, sink: &mut Sink<'_>) {
        let commits: Vec<_> = self
            .steps
            .iter()
            .enumerate()
            .filter_map(|(at, step)| match step {
                Step::Commit(directory) => Some((at, directory)),
                _ => None,
            })
            .collect();
        // Another printer, or commits in different directories, could have
        // printed any of the lines: attribute none of them.
        let Some(&(_, directory)) = commits.first() else {
            return;
        };
        if self.steps.contains(&Step::Printer) || commits.iter().any(|(_, d)| *d != directory) {
            return;
        }
        let Some(directory) = directory else { return };
        let checkouts = sink.checkouts;
        // A commit made outside every recorded checkout is filed under the
        // folder it was made in: the identifier is exact, only its
        // repository's address is unknown.
        let repository = checkouts
            .repository(directory)
            .map_or_else(|| directory.clone(), str::to_owned);
        for found in COMMIT_RESULT.captures_iter(output) {
            let key = found[1].to_ascii_lowercase();
            sink.add(Kind::Commit, &repository, &key, Relation::Made);
        }
        // A quiet commit followed by a step printing HEAD in the same
        // folder, when that is the only line in the output led by a hash.
        let last = commits.last().map_or(0, |(at, _)| *at);
        let head = self.steps[last..]
            .iter()
            .zip(&self.chains[last..])
            .any(|(step, chain)| {
                *chain == self.chains[last]
                    && matches!(step, Step::Head(d) if d.as_ref() == Some(directory))
            });
        let listed = self
            .steps
            .iter()
            .filter(|step| matches!(step, Step::Head(_) | Step::Lister))
            .count();
        if head && listed == 1 {
            only(HEAD_LINE.captures_iter(output), &repository, sink);
        }
        // Pushing HEAD right after the commit sends the commit, or what the
        // same chain made of it (a rebase or merge), as the new tip.
        let pushed = self.steps[last..]
            .iter()
            .zip(&self.chains[last..])
            .any(|(step, chain)| {
                *chain == self.chains[last]
                    && matches!(step, Step::Push(d) if d.as_ref() == Some(directory))
            });
        if pushed {
            only(PUSHED.captures_iter(output), &repository, sink);
        }
    }
}

/// The one commit a set of printed lines names; several name none.
fn only(found: regex::CaptureMatches<'_, '_>, repository: &str, sink: &mut Sink<'_>) {
    let printed: std::collections::BTreeSet<_> =
        found.map(|found| found[1].to_ascii_lowercase()).collect();
    if let [key] = printed.into_iter().collect::<Vec<_>>().as_slice() {
        sink.add(Kind::Commit, repository, key, Relation::Made);
    }
}
