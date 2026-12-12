//! What a recorded shell command did, read literally: the working directory
//! each step ran in, the commits and GitHub items it created, and the pull
//! requests and issues it named. Output is consulted only for identifiers a
//! creating step prints; everything else in it is ignored.
use super::{
    Kind, Relation, dialogue,
    extract::Sink,
    files,
    shell::{self, Item},
};
use regex::Regex;
use std::sync::LazyLock;

mod commits;
use commits::git;

static CREATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:^|[\s;&|('"])gh\s+(pr|issue)\s+create(?:\s|$)"#).expect("constant regex")
});
static REPORTED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:[A-Za-z][A-Za-z ]{0,30}:\s*)?(https://github\.com/[^\s#]+)(?:#[A-Za-z0-9_-]*)?$",
    )
    .expect("constant regex")
});

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// `git commit`, in this directory when known.
    Commit(Option<String>),
    /// Another command that prints `[branch sha] subject` lines.
    Printer,
    /// `git log --oneline -1` or `git rev-parse HEAD`: prints the commit
    /// at HEAD, which after a quiet `git commit` is the one it made.
    Head(Option<String>),
    /// A Git command that may print lines starting with a commit.
    Lister,
    /// `git push` of HEAD: its `old..new  branch -> branch` line names HEAD.
    Push(Option<String>),
    /// `gh pr view 42` and kin: an item named in a repository.
    Named {
        kind: Kind,
        number: u64,
        repository: Option<String>,
        directory: Option<String>,
    },
}

#[derive(Debug, Default)]
pub(super) struct Walk {
    steps: Vec<Step>,
    /// Each step's `&&` chain: steps in one chain ran only if all before
    /// them succeeded.
    chains: Vec<usize>,
    /// The working directory after the command, for a shell that keeps it.
    pub after: Option<String>,
}

const PR_VERBS: [&str; 11] = [
    "view", "checks", "merge", "diff", "comment", "review", "edit", "close", "reopen", "ready",
    "checkout",
];
const ISSUE_VERBS: [&str; 6] = ["view", "comment", "edit", "close", "reopen", "develop"];

/// Read a command run in `cwd`. `None` when it cannot be read literally.
pub(super) fn walk(command: &str, cwd: Option<&str>) -> Option<Walk> {
    walk_in(command, cwd.and_then(crate::project::folder), 0)
}

fn walk_in(command: &str, cwd: Option<String>, nesting: u8) -> Option<Walk> {
    let items = shell::parse(command)?;
    let mut walk = Walk::default();
    // The directory at each subshell depth; `)` restores the outer one.
    let mut stack: Vec<Option<String>> = vec![cwd];
    let mut chain = 0;
    for item in items {
        let simple = match item {
            Item::Close(depth) => {
                stack.truncate(depth);
                continue;
            }
            Item::Command(simple) => simple,
        };
        if !simple.joined {
            chain += 1;
        }
        while stack.len() <= simple.depth {
            let top = stack.last().cloned().flatten();
            stack.push(top);
        }
        let here = stack[simple.depth].clone();
        if let Some(inner) = shell::unwrap(&simple.words) {
            if nesting > 1 {
                return None;
            }
            let inner = walk_in(inner, here, nesting + 1)?;
            // A wrapped list keeps its own chains, apart from the outer one's.
            let base = chain;
            walk.chains.extend(inner.chains.iter().map(|c| base + c));
            walk.steps.extend(inner.steps);
            chain = walk.chains.last().map_or(chain, |last| last + 1);
            continue;
        }
        let words = &simple.words;
        match words.first().cloned().flatten().as_deref() {
            Some("cd" | "pushd") => {
                stack[simple.depth] = match words.get(1) {
                    Some(Some(target)) if words.len() == 2 && target != "-" => {
                        files::absolute(target, here.as_deref())
                    }
                    _ => None,
                };
            }
            Some("popd") => stack[simple.depth] = None,
            Some("git") => walk.push(git(&words[1..], here), chain),
            Some("gh") => walk.push(gh(&words[1..], here), chain),
            _ => {}
        }
    }
    walk.after = stack.first().cloned().flatten();
    Some(walk)
}

fn gh(words: &[Option<String>], here: Option<String>) -> Option<Step> {
    let word = |at: usize| words.get(at).cloned().flatten();
    let kind = match word(0).as_deref() {
        Some("pr") => Kind::PullRequest,
        Some("issue") => Kind::Issue,
        _ => return None,
    };
    let verb = word(1)?;
    let verbs: &[&str] = if kind == Kind::PullRequest {
        &PR_VERBS
    } else {
        &ISSUE_VERBS
    };
    if !verbs.contains(&verb.as_str()) {
        return None;
    }
    // Any word may name the repository (`-R`, `--repo`), so every word must
    // be literal; the item is the first word after the verb.
    let words: Vec<&str> = words[2..]
        .iter()
        .map(Option::as_deref)
        .collect::<Option<_>>()?;
    let mut repository = None;
    let mut rest = Vec::new();
    let mut at = 0;
    while let Some(word) = words.get(at) {
        if matches!(*word, "-R" | "--repo") {
            repository = Some((*words.get(at + 1)?).to_owned());
            at += 1;
        } else if let Some(value) = word.strip_prefix("--repo=") {
            repository = Some(value.to_owned());
        } else {
            rest.push(*word);
        }
        at += 1;
    }
    // Flags may take values: only an item right after the verb is read.
    let number = rest
        .first()
        .and_then(|word| word.trim_start_matches('#').parse::<u64>().ok());
    let repository = match repository {
        Some(name) => Some(github(&name)?),
        None => None,
    };
    Some(Step::Named {
        kind,
        number: number.filter(|n| *n > 0)?,
        repository,
        directory: here,
    })
}

/// `owner/repo` as `gh -R` takes it, or a full address.
fn github(name: &str) -> Option<String> {
    let name = name
        .trim_start_matches("https://")
        .trim_start_matches("github.com/");
    let [owner, repo] = name.split('/').collect::<Vec<_>>()[..] else {
        return None;
    };
    crate::project::address(&format!("github.com/{owner}/{repo}"))
}

impl Walk {
    fn push(&mut self, step: Option<Step>, chain: usize) {
        if let Some(step) = step {
            self.steps.push(step);
            self.chains.push(chain);
        }
    }

    /// Items the command names in its arguments.
    pub fn mentions(&self, sink: &mut Sink<'_>) {
        for step in &self.steps {
            if let Step::Named {
                kind,
                number,
                repository,
                directory,
            } = step
            {
                let repository = repository.clone().or_else(|| {
                    let checkouts = sink.checkouts;
                    directory
                        .as_deref()
                        .and_then(|d| checkouts.repository(d))
                        .filter(|r| r.starts_with("github.com/"))
                        .map(str::to_owned)
                });
                if let Some(repository) = repository {
                    let key = format!("{repository}#{number}");
                    sink.add(*kind, &repository, &key, Relation::Mentioned);
                }
            }
        }
    }
}

/// Identifiers in a successful command's output: what it created, else the
/// GitHub addresses it printed.
pub(super) fn output(command: &str, walk: Option<&Walk>, output: &str, sink: &mut Sink<'_>) {
    if let Some(walk) = walk {
        walk.made(output, sink);
    }
    // `gh pr create` prints the new item's address alone on a line. Wrapped
    // or scripted calls count too: the address itself names the repository.
    let mut created = false;
    for found in CREATE.captures_iter(command) {
        created = true;
        let kind = if &found[1] == "pr" {
            Kind::PullRequest
        } else {
            Kind::Issue
        };
        for line in output.lines() {
            let line = line.trim();
            if dialogue::github(line).is_some() {
                dialogue::urls(line, Relation::Made, Some(kind), sink);
            }
        }
    }
    if !created {
        printed(output, sink);
    }
}

/// GitHub addresses a command printed as its report: alone on a line or
/// after a short label (`Queued: URL`). Addresses inside other text, such
/// as a file or another chat a command printed, are not the command's.
fn printed(output: &str, sink: &mut Sink<'_>) {
    let mut found = std::collections::BTreeSet::new();
    for line in output.lines() {
        if let Some(found_url) = REPORTED.captures(line.trim()) {
            let url = found_url.get(1).expect("constant group").as_str();
            if dialogue::github(url).is_some() {
                found.insert(url);
            }
        }
    }
    // A listing names many items it did not work on.
    if found.len() <= 5 {
        for url in found {
            dialogue::urls(url, Relation::Mentioned, None, sink);
        }
    }
}
