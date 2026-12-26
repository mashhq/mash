//! Explicit acknowledgement phrases and non-recursive preceding-turn context.
use super::super::topics::unicode::word;
use super::{Key, Message, Result, Work, python};
use mash_protocol::insights::analysis::{PreparationChanges, UnitRef};
use std::collections::BTreeMap;

const PHRASES: &[&[&str]] = &[
    &["let", "s", "do", "it"],
    &["go", "for", "it"],
    &["let", "s", "go"],
    &["thank", "you"],
    &["sounds", "good"],
    &["looks", "good"],
    &["looks", "great"],
    &["go", "ahead"],
    &["do", "it"],
    &["makes", "sense"],
    &["got", "it"],
];

pub(super) fn is_ack(text: &str, work: &Work<'_>) -> Result<bool> {
    let mut folded = String::new();
    for (index, ch) in text.chars().enumerate() {
        if index.is_multiple_of(1024) {
            work.check()?;
        }
        if !(word(ch) || python::space(ch) || ".!?,…'’".contains(ch)) {
            return Ok(false);
        }
        // These are the only non-ASCII casefolds that can participate in this
        // fixed ASCII vocabulary. Other word characters cannot become a match.
        if ch.is_ascii() {
            folded.push(ch.to_ascii_lowercase());
        } else if ch == 'ſ' {
            folded.push('s');
        } else if ch == '\u{212a}' {
            folded.push('k');
        } else if word(ch) {
            return Ok(false);
        } else {
            folded.push(ch);
        }
    }
    let words: Vec<_> = folded
        .split(|ch| !word(ch))
        .filter(|word| !word.is_empty())
        .collect();
    if words.is_empty() {
        return Ok(false);
    }
    let mut index = 0;
    while index < words.len() {
        work.check()?;
        if let Some(phrase) = PHRASES
            .iter()
            .find(|phrase| words[index..].starts_with(phrase))
        {
            index += phrase.len();
        } else {
            let token = words[index];
            if !(matches!(
                token,
                "yes" | "yeah" | "yep" | "yup" | "okay" | "ok" | "thanks" | "sure" | "lgtm"
            ) || token.len() >= 4 && token.as_bytes().chunks(2).all(|pair| pair == b"ok"))
            {
                return Ok(false);
            }
            index += 1;
        }
    }
    Ok(true)
}

pub(super) fn reference(key: Key<'_>) -> UnitRef {
    UnitRef {
        source_id: key.0.to_owned(),
        chat_id: key.1.to_owned(),
        turn_id: key.2.map(str::to_owned),
        memory_id: None,
    }
}

pub(super) fn contextualize<'a>(
    contents: &mut BTreeMap<Key<'a>, String>,
    units: &BTreeMap<Key<'a>, Vec<Message<'a>>>,
    changes: &mut PreparationChanges,
    baseline: usize,
    work: &Work<'_>,
) -> Result<BTreeMap<Key<'a>, Vec<UnitRef>>> {
    let mut ordered: Vec<_> = units.iter().collect();
    ordered.sort_by_key(|(key, rows)| {
        (
            key.0,
            key.1,
            rows.iter().map(|message| message.row.ordinal).min(),
            key.2.unwrap_or(""),
        )
    });
    let mut preceding: BTreeMap<(&str, &str), Key<'a>> = BTreeMap::new();
    let mut references = BTreeMap::new();
    let mut extra = 0_usize;
    for (key, rows) in ordered {
        work.check()?;
        // Preserve released behavior: classification uses dataset message order,
        // while cleaned content uses ordinal order. The DTO has no ancestry.
        let original = rows
            .iter()
            .map(|message| message.content)
            .collect::<Vec<_>>()
            .join("\n");
        if !is_ack(&original, work)? {
            if !python::blank(&contents[key]) {
                preceding.insert((key.0, key.1), *key);
            }
            continue;
        }
        let Some(previous) = preceding.get(&(key.0, key.1)) else {
            changes.context_unavailable_units += 1;
            continue;
        };
        let prior = &contents[previous];
        let start = prior
            .char_indices()
            .rev()
            .nth(3999)
            .map_or(0, |(index, _)| index);
        let added = prior.len() - start + 2;
        extra = extra
            .checked_add(added)
            .and_then(|bytes| bytes.checked_add(previous.0.len()))
            .and_then(|bytes| bytes.checked_add(previous.1.len()))
            .and_then(|bytes| bytes.checked_add(previous.2.map_or(0, str::len)))
            .ok_or(super::Error::Budget)?;
        super::footprint::borrowed(baseline, extra, work)?;
        let content = format!("{}\n\n{}", &prior[start..], contents[key]);
        contents.insert(*key, content);
        references.insert(*key, vec![reference(*previous)]);
        changes.contextualized_units += 1;
    }
    Ok(references)
}
