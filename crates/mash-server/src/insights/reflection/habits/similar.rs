//! Group candidate instructions by bounded word overlap, not model inference.
use super::{Line, Result, Work, reference};
use crate::insights::{
    analysis::topics::{Error, unicode},
    reflection::Error as ReflectionError,
};
use mash_protocol::insights::reflection::SimilarInstruction;
use regex::Regex;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

const COMMON: &str = "the a an and or to of in on for with is it this that be we you i me my our your can could would should please just like so do does did are was were at as by from if then than also any all some what how not but have has had will there here its it's i'm let's let us";
const ASSENT: &str = "ok okay yes yep yeah sure please thanks thank you continue go ahead on proceed carry keep going do it that this sounds good great fine lgtm next step steps the with and then now same again sounds good aight alright cool nice perfect awesome";
static URL: LazyLock<std::result::Result<Regex, regex::Error>> =
    LazyLock::new(|| Regex::new(r"\w+://[^\s\x1c-\x1f]+"));
static PATH: LazyLock<std::result::Result<Regex, regex::Error>> =
    LazyLock::new(|| Regex::new(r"[^\s\x1c-\x1f]*[/\\][^\s\x1c-\x1f]*|[^\s\x1c-\x1f]+\.\w{1,5}\b"));
static NUMBER: LazyLock<std::result::Result<Regex, regex::Error>> =
    LazyLock::new(|| Regex::new(r"\d+"));
static WORD: LazyLock<std::result::Result<Regex, regex::Error>> =
    LazyLock::new(|| Regex::new(r"[a-z][a-z']+"));

fn regex(pattern: &std::result::Result<Regex, regex::Error>) -> Result<&Regex> {
    pattern
        .as_ref()
        .map_err(|_| ReflectionError::InvalidDataset("invalid reflection word pattern"))
}

pub(super) fn words(line: &str, work: &Work<'_>) -> Result<BTreeSet<String>> {
    work.check()?;
    let folded = unicode::casefold(line, work)?.replace('’', "'");
    let links = regex(&URL)?.replace_all(&folded, " ");
    let paths = regex(&PATH)?.replace_all(&links, " ");
    let text = regex(&NUMBER)?.replace_all(&paths, " ");
    let mut output = BTreeSet::new();
    for word in regex(&WORD)?.find_iter(&text) {
        work.check()?;
        if !COMMON
            .split_ascii_whitespace()
            .any(|common| common == word.as_str())
        {
            output.insert(word.as_str().to_owned());
        }
    }
    Ok(output)
}

fn prefix<'a>(
    words: &'a BTreeSet<String>,
    frequency: &BTreeMap<&str, usize>,
    work: &Work<'_>,
) -> Result<Vec<&'a str>> {
    let mut ranked = BTreeSet::new();
    for word in words {
        work.check()?;
        ranked.insert((frequency[word.as_str()], word.as_str()));
    }
    Ok(ranked
        .into_iter()
        .take(words.len() - words.len().div_ceil(2) + 1)
        .map(|(_, word)| word)
        .collect())
}

struct Group<'a, 'h> {
    words: &'a BTreeSet<String>,
    lines: Vec<&'a Line<'h>>,
}

#[expect(
    clippy::cast_precision_loss,
    reason = "word counts from at most280-character lines are exactly representable"
)]
pub(super) fn build(found: &[Line<'_>], work: &Work<'_>) -> Result<Vec<SimilarInstruction>> {
    let mut candidates = Vec::new();
    candidates
        .try_reserve_exact(found.len())
        .map_err(|_| Error::Budget)?;
    for line in found {
        work.check()?;
        let tokens = words(line.text, work)?;
        if tokens.len() >= 3
            && !tokens
                .iter()
                .all(|word| ASSENT.split_ascii_whitespace().any(|assent| assent == word))
        {
            candidates.push((tokens, line));
        }
    }
    let mut frequency = BTreeMap::new();
    for (words, _) in &candidates {
        for word in words {
            work.check()?;
            *frequency.entry(word.as_str()).or_insert(0_usize) += 1;
        }
    }
    let mut groups: Vec<Group<'_, '_>> = Vec::new();
    let mut index = BTreeMap::<&str, Vec<usize>>::new();
    for (words, line) in &candidates {
        work.check()?;
        let prefix = prefix(words, &frequency, work)?;
        let mut possible = BTreeSet::new();
        for word in &prefix {
            work.check()?;
            if let Some(numbers) = index.get(word) {
                for number in numbers {
                    work.check()?;
                    possible.insert(*number);
                }
            }
        }
        let mut best = None;
        for number in possible {
            work.check()?;
            let leader = groups[number].words;
            let intersection = words.intersection(leader).count();
            let union = words.len() + leader.len() - intersection;
            let similarity = intersection as f64 / union as f64;
            if similarity >= 0.5 && best.is_none_or(|(score, _)| similarity > score) {
                best = Some((similarity, number));
            }
        }
        let number = if let Some((_, number)) = best {
            number
        } else {
            let number = groups.len();
            groups.push(Group {
                words,
                lines: Vec::new(),
            });
            for word in prefix {
                index.entry(word).or_default().push(number);
            }
            number
        };
        groups[number].lines.push(line);
    }
    ranked(&groups, work)
}

fn ranked(groups: &[Group<'_, '_>], work: &Work<'_>) -> Result<Vec<SimilarInstruction>> {
    let mut ranked = BTreeMap::new();
    for (position, group) in groups.iter().enumerate() {
        work.check()?;
        let mut roots = BTreeSet::new();
        let mut references = Vec::new();
        let mut wordings = BTreeMap::new();
        for line in &group.lines {
            work.check()?;
            if roots.insert(line.root) && references.len() < 8 {
                references.push(reference(line.message));
            }
            *wordings.entry(&line.key).or_insert(0_usize) += 1;
        }
        if roots.len() < 3 || wordings.len() < 2 {
            continue;
        }
        let maximum = wordings.values().copied().max().unwrap_or(0);
        let text = group
            .lines
            .iter()
            .find(|line| wordings[&line.key] == maximum)
            .ok_or(ReflectionError::InvalidDataset(
                "missing instruction wording",
            ))?
            .text;
        ranked.insert(
            (
                Reverse(roots.len()),
                Reverse(group.lines.len()),
                text,
                position,
            ),
            SimilarInstruction {
                text: text.to_owned(),
                variants: wordings.len() as u64,
                chats: roots.len() as u64,
                times: group.lines.len() as u64,
                messages: references,
            },
        );
    }
    Ok(ranked.into_values().take(10).collect())
}
