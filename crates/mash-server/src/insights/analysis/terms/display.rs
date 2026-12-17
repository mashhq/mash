//! Display-only path/phrase exclusion, sharing the preparation matchers.
use super::{Controls, Error, Result, Work, unicode};
use crate::insights::analysis::{prepare, topics};
use std::collections::BTreeSet;

pub(super) fn admit(words: &[String], contents: &[String], work: &Work<'_>) -> Result<()> {
    let bytes = words
        .iter()
        .chain(contents)
        .try_fold(0_usize, |sum, text| {
            work.check()?;
            sum.checked_add(text.len()).ok_or(Error::Budget)
        })?;
    // Text copies, character indices, sets, stable sort and matching scratch.
    work.allocation(
        bytes
            .saturating_mul(96)
            .saturating_add(words.len().saturating_mul(128)),
    )
}

fn words(path: &str) -> impl Iterator<Item = &str> {
    path.split(|value| !topics::unicode::word(value))
        .filter(|value| value.chars().count() >= 2)
}

pub(super) fn mask(
    vocabulary: &[String],
    contents: &[String],
    controls: &Controls,
    work: &Work<'_>,
) -> Result<Vec<bool>> {
    let phrases = prepare::phrases::Phrases::new(&controls.label_exclude_terms, work)
        .map_err(|error| failure(&error))?;
    let mut path_words = BTreeSet::new();
    if controls.label_exclude_paths {
        let paths = prepare::clean::paths(work).map_err(|error| failure(&error))?;
        for content in contents {
            work.check()?;
            for range in prepare::clean::path_ranges(content, &paths, work)
                .map_err(|error| failure(&error))?
            {
                for token in words(&content[range]) {
                    path_words.insert(unicode::casefold(token, work)?);
                }
            }
        }
    }
    let mut allowed = Vec::new();
    for term in vocabulary {
        work.check()?;
        let (_, removed) = phrases
            .remove(term, work)
            .map_err(|error| failure(&error))?;
        let mut path = false;
        if removed == 0 {
            for token in term
                .split(prepare::python::space)
                .filter(|token| !token.is_empty())
            {
                path |= path_words.contains(&unicode::casefold(token, work)?);
            }
        }
        allowed.push(removed == 0 && !path);
    }
    Ok(allowed)
}

fn failure(value: &prepare::Failure) -> Error {
    match value {
        prepare::Failure::Work(error) => *error,
        _ => Error::Invalid("display exclusion pattern"),
    }
}
