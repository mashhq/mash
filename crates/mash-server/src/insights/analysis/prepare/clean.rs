//! Reproducible analysis-only cleaning with cross-chat paragraph support.
use super::super::topics::unicode::{alnum_ranges, word};
use super::{Error, Key, Message, Result, Work, notices, phrases::Phrases, python};
use mash_protocol::insights::analysis::{Controls, PreparationChanges};
use regex::{Regex, RegexBuilder};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

pub(in crate::insights::analysis) fn paths(work: &Work<'_>) -> Result<Regex> {
    let mut class = String::from("[_");
    for (start, end) in alnum_ranges() {
        work.check()?;
        write!(class, "\\u{{{start:x}}}-\\u{{{end:x}}}").map_err(|_| Error::Budget)?;
    }
    class.push(']');
    let whitespace = r"\s\x{1c}-\x{1f}";
    // The full expression is assembled separately to avoid regex Unicode \w
    // admitting characters assigned after Python 3.12's frozen Unicode 15.
    let pattern = format!(
        r#"(?:[A-Za-z]:[\\/]|\.{{1,2}}/|~/|/)[^{whitespace}<>"'`]+|(?:[{}.-]+/)+[{}.-]+\.[A-Za-z0-9]+"#,
        &class[1..class.len() - 1],
        &class[1..class.len() - 1]
    );
    work.allocation(pattern.len().saturating_add(4 * 1024 * 1024))?;
    let result = RegexBuilder::new(&pattern)
        .size_limit(4 * 1024 * 1024)
        .build()
        .map_err(|_| Error::Invalid("path exclusion pattern"))?;
    work.check()?;
    Ok(result)
}

pub(in crate::insights::analysis) fn path_ranges(
    text: &str,
    paths: &Regex,
    work: &Work<'_>,
) -> Result<Vec<std::ops::Range<usize>>> {
    work.allocation(text.len().saturating_mul(16))?;
    let mut ranges = Vec::new();
    let mut scan = 0;
    while let Some(found) = paths.find_at(text, scan) {
        work.check()?;
        if text[..found.start()]
            .chars()
            .next_back()
            .is_some_and(|ch| word(ch) || ch == ':' || ch == '/')
        {
            scan = found.start()
                + text[found.start()..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8);
            continue;
        }
        ranges.push(found.range());
        scan = found.end();
    }
    Ok(ranges)
}

pub(super) fn remove_paths(text: &str, paths: &Regex, work: &Work<'_>) -> Result<(String, u64)> {
    let ranges = path_ranges(text, paths, work)?;
    let mut output = String::new();
    let mut copied = 0;
    for range in &ranges {
        output.push_str(&text[copied..range.start]);
        output.push(' ');
        copied = range.end;
    }
    output.push_str(&text[copied..]);
    Ok((output, ranges.len() as u64))
}

pub(super) fn clean<'a>(
    messages: &BTreeMap<Key<'a>, Vec<Message<'a>>>,
    controls: &Controls,
    work: &Work<'_>,
) -> Result<(BTreeMap<Key<'a>, String>, PreparationChanges)> {
    let mut changes = PreparationChanges::default();
    let paragraphs =
        Regex::new(r"\n[\s\x{1c}-\x{1f}]*\n").map_err(|_| Error::Invalid("paragraph pattern"))?;
    let mut contents = BTreeMap::new();
    for (key, rows) in messages {
        work.check()?;
        let mut sorted: Vec<_> = rows.iter().collect();
        sorted.sort_by_key(|row| row.row.ordinal);
        let mut texts = Vec::new();
        for row in sorted {
            if controls.exclude_runtime_notices {
                let (text, removed) = notices::remove(row.content, work)?;
                changes.runtime_notices += removed;
                texts.push(text);
            } else {
                texts.push(row.content.to_owned());
            }
        }
        contents.insert(*key, texts.join("\n"));
    }
    let mut occurrences: BTreeMap<String, BTreeSet<(&str, &str)>> = BTreeMap::new();
    if controls.exclude_repeated_paragraphs {
        for (key, content) in &contents {
            work.check()?;
            for paragraph in paragraphs.split(content) {
                let normalized = python::normalized(paragraph);
                if normalized.chars().count() >= 80 {
                    occurrences
                        .entry(normalized)
                        .or_default()
                        .insert((key.0, key.1));
                }
            }
        }
    }
    let repeated: BTreeSet<_> = occurrences
        .into_iter()
        .filter(|(_, chats)| chats.len() >= 3)
        .map(|(text, _)| text)
        .collect();
    let phrases = Phrases::new(&controls.exclude_terms, work)?;
    let paths = controls.exclude_paths.then(|| paths(work)).transpose()?;
    for content in contents.values_mut() {
        work.check()?;
        if !repeated.is_empty() {
            *content = paragraphs
                .split(content)
                .filter(|paragraph| {
                    if repeated.contains(&python::normalized(paragraph)) {
                        changes.repeated_paragraphs += 1;
                        false
                    } else {
                        true
                    }
                })
                .collect::<Vec<_>>()
                .join("\n\n");
        }
        if let Some(paths) = &paths {
            let (text, removed) = remove_paths(content, paths, work)?;
            *content = text;
            changes.removed_paths += removed;
        }
        let (text, removed) = phrases.remove(content, work)?;
        *content = text;
        changes.removed_terms += removed;
    }
    Ok((contents, changes))
}
