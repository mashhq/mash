//! Literal Python re.IGNORECASE terms, bounded by the validated control limits.
use super::super::topics::unicode::{simple_lower, word};
use super::{Result, Work};
use std::collections::BTreeMap;

pub(in crate::insights) fn canonical(ch: char) -> char {
    // Frozen CPython 3.12 re._casefix equivalence classes after simple lowercase.
    match simple_lower(ch) {
        'ı' => 'i',
        'ſ' => 's',
        'μ' => 'µ',
        'ι' | 'ι' => '\u{345}',
        'ΐ' => 'ΐ',
        'ΰ' => 'ΰ',
        'ϐ' => 'β',
        'ϵ' => 'ε',
        'ϑ' => 'θ',
        'ϰ' => 'κ',
        'ϖ' => 'π',
        'ϱ' => 'ρ',
        'σ' => 'ς',
        'ϕ' => 'φ',
        'ᲀ' => 'в',
        'ᲁ' => 'д',
        'ᲂ' => 'о',
        'ᲃ' => 'с',
        'ᲄ' | 'ᲅ' => 'т',
        'ᲆ' => 'ъ',
        'ᲇ' => 'ѣ',
        'ꙋ' => 'ᲈ',
        'ẛ' => 'ṡ',
        'ﬆ' => 'ﬅ',
        other => other,
    }
}

pub(in crate::insights::analysis) struct Phrases(BTreeMap<char, Vec<Vec<char>>>);
impl Phrases {
    pub(in crate::insights::analysis) fn new(terms: &[String], work: &Work<'_>) -> Result<Self> {
        let mut ordered: Vec<_> = terms.iter().collect();
        ordered.sort_by_key(|term| std::cmp::Reverse(term.chars().count()));
        let mut patterns: BTreeMap<char, Vec<Vec<char>>> = BTreeMap::new();
        for term in ordered {
            work.check()?;
            let chars: Vec<_> = term.chars().map(canonical).collect();
            if let Some(first) = chars.first() {
                patterns.entry(*first).or_default().push(chars);
            }
        }
        Ok(Self(patterns))
    }

    pub(in crate::insights::analysis) fn remove(
        &self,
        text: &str,
        work: &Work<'_>,
    ) -> Result<(String, u64)> {
        if self.0.is_empty() {
            return Ok((text.to_owned(), 0));
        }
        work.allocation(text.len().saturating_mul(20))?;
        let chars: Vec<_> = text.char_indices().collect();
        let mut output = String::new();
        let mut index = 0;
        let mut copied = 0;
        let mut removed = 0;
        while index < chars.len() {
            work.check()?;
            if index > 0 && word(chars[index - 1].1) {
                index += 1;
                continue;
            }
            let length = self
                .0
                .get(&canonical(chars[index].1))
                .and_then(|patterns| {
                    patterns.iter().find(|pattern| {
                        let end = index + pattern.len();
                        end <= chars.len()
                            && (end == chars.len() || !word(chars[end].1))
                            && pattern
                                .iter()
                                .zip(&chars[index..end])
                                .all(|(expected, (_, ch))| *expected == canonical(*ch))
                    })
                })
                .map(Vec::len);
            if let Some(length) = length {
                output.push_str(&text[copied..chars[index].0]);
                output.push(' ');
                index += length;
                copied = chars.get(index).map_or(text.len(), |(offset, _)| *offset);
                removed += 1;
            } else {
                index += 1;
            }
        }
        output.push_str(&text[copied..]);
        Ok((output, removed))
    }
}
