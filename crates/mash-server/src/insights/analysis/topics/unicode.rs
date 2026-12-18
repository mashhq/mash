//! Python3.12 lowercase/word predicates, with NFKD audited against frozen Unicode15.
#[cfg(test)]
use super::{Error, Result, Work};
#[cfg(test)]
use unicode_normalization::char::{canonical_combining_class, decompose_compatible};

#[rustfmt::skip]
#[path = "unicode15_data.rs"]
mod data;

fn contains(ranges: &[(u32, u32)], value: char) -> bool {
    let value = u32::from(value);
    let index = ranges.partition_point(|(start, _)| *start <= value);
    index > 0 && value <= ranges[index - 1].1
}

pub(crate) fn word(value: char) -> bool {
    value == '_' || contains(data::ALNUM, value)
}

pub(crate) fn alnum_ranges() -> &'static [(u32, u32)] {
    data::ALNUM
}

/// `CPython`'s simple lowercase picks the first scalar of its extended lower entry.
/// Unlike str.lower, this primitive has no contextual final-sigma substitution.
pub(crate) fn simple_lower(value: char) -> char {
    data::LOWER
        .binary_search_by_key(&u32::from(value), |(key, _)| *key)
        .ok()
        .and_then(|index| data::LOWER[index].1.chars().next())
        .unwrap_or(value)
}

#[cfg(test)]
fn cased(value: char) -> bool {
    contains(data::CASED, value)
}
#[cfg(test)]
fn ignorable(value: char) -> bool {
    contains(data::IGNORABLE, value)
}

/// Modern normalization tables must not assign meaning to Python15-unassigned text.
#[cfg(test)]
pub(super) fn stripped(value: char, output: &mut String) {
    if !contains(data::ASSIGNED, value) {
        output.push(value);
        return;
    }
    decompose_compatible(value, |part| {
        if canonical_combining_class(part) == 0 {
            output.push(part);
        }
    });
}

#[cfg(test)]
pub(super) fn prepare(text: &str, work: &Work<'_>) -> Result<String> {
    transform(text, true, work)
}

/// Python3.12 str.lower, without accent stripping or compatibility normalization.
#[cfg(test)]
pub(crate) fn lower(text: &str, work: &Work<'_>) -> Result<String> {
    transform(text, false, work)
}

/// Python3.12 str.casefold, including full multi-scalar mappings; no normalization.
#[cfg(test)]
pub(crate) fn casefold(text: &str, work: &Work<'_>) -> Result<String> {
    work.allocation(text.len())?;
    let mut output = String::new();
    output.try_reserve(text.len()).map_err(|_| Error::Budget)?;
    let mut scalar = [0; 4];
    for (count, value) in text.chars().enumerate() {
        if count % 1024 == 0 {
            work.check()?;
        }
        let folded = data::CASEFOLD
            .binary_search_by_key(&u32::from(value), |(key, _)| *key)
            .map_or_else(
                |_| value.encode_utf8(&mut scalar) as &str,
                |index| data::CASEFOLD[index].1,
            );
        let needed = output
            .len()
            .checked_add(folded.len())
            .ok_or(Error::Budget)?;
        work.allocation(needed)?;
        if needed > output.capacity() {
            output
                .try_reserve_exact(needed - output.len())
                .map_err(|_| Error::Budget)?;
        }
        output.push_str(folded);
    }
    Ok(output)
}

#[cfg(test)]
fn transform(text: &str, normalize: bool, work: &Work<'_>) -> Result<String> {
    work.allocation(text.len())?;
    let mut output = String::new();
    output.try_reserve(text.len()).map_err(|_| Error::Budget)?;
    let mut preceding_cased = false;
    let mut chars = text.chars().peekable();
    let mut count = 0;
    let mut chunk = String::new();
    while let Some(value) = chars.next() {
        if count % 1024 == 0 {
            work.check()?;
        }
        count += 1;
        chunk.clear();
        if value == 'Σ' {
            let following_cased = chars
                .clone()
                .find(|value| !ignorable(*value))
                .is_some_and(cased);
            chunk.push(if preceding_cased && !following_cased {
                'ς'
            } else {
                'σ'
            });
        } else if let Ok(index) =
            data::LOWER.binary_search_by_key(&u32::from(value), |(key, _)| *key)
        {
            for part in data::LOWER[index].1.chars() {
                chunk.push(part);
            }
        } else {
            chunk.push(value);
        }
        if normalize {
            let mut decomposed = String::new();
            for part in chunk.chars() {
                stripped(part, &mut decomposed);
            }
            chunk = decomposed;
        }
        let needed = output.len().checked_add(chunk.len()).ok_or(Error::Budget)?;
        work.allocation(needed)?;
        if needed > output.capacity() {
            output
                .try_reserve_exact(needed - output.len())
                .map_err(|_| Error::Budget)?;
        }
        output.push_str(&chunk);
        if !ignorable(value) {
            preceding_cased = cased(value);
        }
    }
    Ok(output)
}
