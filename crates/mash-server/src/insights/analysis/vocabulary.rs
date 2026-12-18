//! Sparse Unicode1–2gram features, preserving stopword timing and corpus DF/IDF.
use super::matrix::Csr;
use super::{Error, Result, Work, stopwords, unicode};
use std::collections::BTreeMap;

pub(in super::super) struct Vocabulary {
    pub matrix: Csr,
    pub words: Vec<String>,
    pub usable: Vec<bool>,
}

fn counts(text: &str, work: &Work<'_>) -> Result<BTreeMap<String, u64>> {
    let prepared = unicode::prepare(text, work)?;
    let mut result = BTreeMap::<String, u64>::new();
    let mut previous: Option<&str> = None;
    for (checked, token) in prepared.split(|value| !unicode::word(value)).enumerate() {
        if checked % 1024 == 0 {
            work.check()?;
        }
        if token.chars().count() < 2 || stopwords::WORDS.binary_search(&token).is_ok() {
            continue;
        }
        for term in
            std::iter::once(token.to_owned()).chain(previous.map(|p| format!("{p} {token}")))
        {
            let count = result.entry(term).or_default();
            *count = count.checked_add(1).ok_or(Error::Budget)?;
        }
        previous = Some(token);
    }
    Ok(result)
}

pub(in super::super) fn build(
    contents: &[String],
    raw_counts: bool,
    work: &Work<'_>,
) -> Result<Vocabulary> {
    let min_df = if contents.len() >= 20 { 2 } else { 1 };
    let max_share = if contents.len() >= 10 { 0.5 } else { 1.0 };
    with_limits(contents, raw_counts, min_df, max_share, work)
}

/// Supplied categories retain rare and ubiquitous display words; discovery
/// retains its original adaptive document-frequency limits through `build`.
#[expect(clippy::cast_precision_loss, reason = "at most100000 admitted units")]
pub(in super::super) fn with_limits(
    contents: &[String],
    raw_counts: bool,
    min_df: usize,
    max_share: f64,
    work: &Work<'_>,
) -> Result<Vocabulary> {
    work.check()?;
    if min_df == 0 || !max_share.is_finite() || !(0.0..=1.0).contains(&max_share) {
        return Err(Error::Invalid("invalid vocabulary document limits"));
    }
    if contents.len() > 100_000 {
        return Err(Error::Budget);
    }
    let text_bytes = contents.iter().try_fold(0usize, |total, text| {
        total.checked_add(text.len()).ok_or(Error::Budget)
    })?;
    if text_bytes > 64_000_000 {
        return Err(Error::Budget);
    }
    // Conservative temporary map/string allowance, admitted before tokenization.
    work.allocation(text_bytes.checked_mul(128).ok_or(Error::Budget)?)?;
    let mut rows = Vec::new();
    rows.try_reserve_exact(contents.len())
        .map_err(|_| Error::Budget)?;
    let mut totals = BTreeMap::<String, (u64, usize)>::new();
    for text in contents {
        work.check()?;
        let row = counts(text, work)?;
        for (word, count) in &row {
            let (total, documents) = totals.entry(word.clone()).or_default();
            *total = total.checked_add(*count).ok_or(Error::Budget)?;
            *documents += 1;
        }
        rows.push(row);
    }
    let max_df = contents.len() as f64 * max_share;
    let mut eligible: Vec<_> = totals
        .iter()
        .filter(|(_, (_, df))| *df >= min_df && *df as f64 <= max_df)
        .collect();
    // Corpus frequency first. Lexical ties are deterministic and recipe-visible;
    // NumPy's default argsort tie ordering is not a portable stable contract.
    eligible.sort_by(|(left, (a, _)), (right, (b, _))| b.cmp(a).then_with(|| left.cmp(right)));
    eligible.truncate(20_000);
    eligible.sort_by_key(|(word, _)| *word);
    if eligible.is_empty() {
        return Err(Error::Invalid("no_vocabulary"));
    }
    let words: Vec<String> = eligible.iter().map(|(word, _)| (*word).clone()).collect();
    let selected: BTreeMap<&str, usize> = words
        .iter()
        .enumerate()
        .map(|(i, word)| (word.as_str(), i))
        .collect();
    let idf: Vec<_> = eligible
        .iter()
        .map(|(_, (_, df))| ((contents.len() as f64 + 1.0) / (*df as f64 + 1.0)).ln() + 1.0)
        .collect();
    let mut offsets = vec![0];
    let mut indices = Vec::new();
    let mut values = Vec::new();
    let mut usable = Vec::new();
    for row in rows {
        work.check()?;
        let start = values.len();
        for (word, count) in row {
            let Some(column) = selected.get(word.as_str()).copied() else {
                continue;
            };
            indices.try_reserve(1).map_err(|_| Error::Budget)?;
            values.try_reserve(1).map_err(|_| Error::Budget)?;
            indices.push(column);
            values.push(if raw_counts {
                count as f64
            } else {
                (1.0 + (count as f64).ln()) * idf[column]
            });
        }
        if !raw_counts {
            let norm = values[start..]
                .iter()
                .map(|value| value * value)
                .sum::<f64>()
                .sqrt();
            if norm > 0.0 {
                for value in &mut values[start..] {
                    *value /= norm;
                }
            }
        }
        usable.push(values.len() > start);
        offsets.push(values.len());
    }
    let matrix = Csr::new(contents.len(), words.len(), offsets, indices, values, work)?;
    Ok(Vocabulary {
        matrix,
        words,
        usable,
    })
}
