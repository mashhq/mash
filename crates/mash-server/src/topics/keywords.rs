//! Small, deterministic c-TF-IDF representation of stored dialogue groups.
use std::collections::{BTreeMap, BTreeSet};

const STOP: &str = "a an and are as at be been but by can could did do does for from had has have he her here him his how i if in into is it its just like may me more my no not of on one or our out please so some than that the their them then there these they this those to too up us use used using very was we were what when where which who why will with would you your";

pub(crate) fn terms(text: &str) -> Vec<String> {
    text.split(|character: char| !character.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|word| {
            (3..=32).contains(&word.chars().count())
                && word.chars().any(char::is_alphabetic)
                && !STOP.split_ascii_whitespace().any(|stop| stop == word)
        })
        .collect()
}

/// Each document is all selected dialogue evidence for one topic. The
/// average document length and class word frequency define c-TF-IDF;
/// alphabetical ties make labels independent of map iteration order.
#[expect(
    clippy::cast_precision_loss,
    reason = "bounded topic word counts used for ranking"
)]
pub(crate) fn labels(documents: &[Vec<String>]) -> Vec<String> {
    let counts: Vec<BTreeMap<&str, usize>> = documents
        .iter()
        .map(|document| {
            let mut counts = BTreeMap::new();
            for word in document {
                *counts.entry(word.as_str()).or_default() += 1;
            }
            counts
        })
        .collect();
    let mut frequency = BTreeMap::<&str, usize>::new();
    for document in &counts {
        for (word, count) in document {
            *frequency.entry(word).or_default() += count;
        }
    }
    let average =
        documents.iter().map(Vec::len).sum::<usize>() as f64 / documents.len().max(1) as f64;
    counts
        .iter()
        .zip(documents)
        .map(|(counts, document)| {
            let mut weighted: Vec<(&str, f64)> = counts
                .iter()
                .map(|(word, count)| {
                    (
                        *word,
                        *count as f64 / document.len().max(1) as f64
                            * (1.0 + average / frequency[word] as f64).ln(),
                    )
                })
                .collect();
            weighted.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(b.0)));
            let mut title = String::new();
            for (word, _) in weighted.into_iter().take(3) {
                let separator = if title.is_empty() { "" } else { " · " };
                if title.chars().count() + separator.chars().count() + word.chars().count() > 80 {
                    break;
                }
                title.push_str(separator);
                title.push_str(word);
            }
            if title.is_empty() {
                "Dialogue".into()
            } else {
                title
            }
        })
        .collect()
}

pub(crate) fn sources<'a>(members: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    members
        .map(|(node, chat)| mash_history::history::chat_key(node, chat))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_distinguish_classes_and_repeat_deterministically() {
        let documents = vec![
            terms("postgres postgres migration database the we"),
            terms("svelte svelte dashboard component"),
        ];
        let result = labels(&documents);
        assert!(result[0].starts_with("postgres"));
        assert!(result[1].starts_with("svelte"));
        assert_eq!(result, labels(&documents));
        assert_eq!(terms("the YOUR 123 a Go Rust"), ["rust"]);
    }
}
