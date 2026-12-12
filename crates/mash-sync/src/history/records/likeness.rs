//! Whether two statements may conflict: about the same subject, not saying
//! the same. Read from the words of each statement's full-text key (weight A
//! of `search_text`, which `search_text.rs` writes), without a model.
//!
//! The words are what PostgreSQL's `simple` configuration makes of the
//! masked statement: lower-case, unstemmed, punctuation split. Two
//! statements may conflict when
//!
//! - their subject words (every word but the short function words below and
//!   the negations) overlap by at least [`THRESHOLD`] percent of the words
//!   either has, and at least two are shared: the same subject;
//! - and they differ in polarity (one says "not", "never", "don't" or
//!   "avoid" and the other does not), or each has a subject word the other
//!   lacks: one value put in place of another, such as "tabs" and "spaces"
//!   or port "8790" and "8791".
//!
//! Two statements with the same words, or where one only adds words to the
//! other, restate or elaborate one thing: that is the duplicate check's
//! (`find_record_matches`), not a conflict. Below the threshold they are
//! about different things. A single changed word is flagged once the two
//! share three subject words; a wording that changes several words at once
//! is not, which keeps a reworded agreement out at the cost of missing a
//! contradiction phrased very differently.
use std::collections::BTreeSet;

/// The least overlap of subject words, in percent, for the same subject.
pub(super) const THRESHOLD: usize = 60;

/// Words that say how, not what. "do" is here; its negation "don" (from
/// "don't" once punctuation is split) is a negation.
const FUNCTION: &[&str] = &[
    "a", "about", "after", "again", "all", "also", "am", "an", "and", "any", "are", "as", "at",
    "be", "because", "been", "before", "being", "both", "but", "by", "can", "could", "d", "did",
    "do", "does", "doing", "each", "either", "every", "for", "from", "had", "has", "have", "he",
    "her", "here", "his", "how", "i", "if", "in", "instead", "into", "is", "it", "its", "ll", "m",
    "may", "me", "might", "must", "my", "of", "on", "once", "one", "only", "or", "our", "ours",
    "over", "re", "rather", "s", "shall", "she", "should", "so", "such", "t", "than", "that",
    "the", "their", "them", "then", "there", "these", "they", "this", "those", "through", "to",
    "too", "under", "until", "up", "us", "ve", "very", "was", "we", "were", "what", "when",
    "where", "whether", "which", "while", "who", "whom", "why", "will", "with", "would", "you",
    "your",
];

/// Words that turn a statement around.
const NEGATIONS: &[&str] = &[
    "aren", "avoid", "cannot", "couldn", "didn", "doesn", "don", "hasn", "haven", "isn", "mustn",
    "neither", "never", "no", "nor", "not", "nothing", "shouldn", "wasn", "weren", "without",
    "won", "wouldn",
];

/// One statement's words as the comparison reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Words {
    all: BTreeSet<String>,
    subject: BTreeSet<String>,
    negated: bool,
}

impl Words {
    pub(super) fn new(lexemes: impl IntoIterator<Item = String>) -> Self {
        let all: BTreeSet<String> = lexemes.into_iter().collect();
        let negated = all.iter().any(|word| NEGATIONS.contains(&word.as_str()));
        let subject = all
            .iter()
            .filter(|word| {
                !FUNCTION.contains(&word.as_str()) && !NEGATIONS.contains(&word.as_str())
            })
            .cloned()
            .collect();
        Self {
            all,
            subject,
            negated,
        }
    }

    /// The words that name what the statement is about.
    pub(super) fn subject(&self) -> impl Iterator<Item = &str> {
        self.subject.iter().map(String::as_str)
    }
}

/// The share of subject words the two have in common, in percent, when they
/// may conflict.
pub(super) fn may_conflict(left: &Words, right: &Words) -> Option<u32> {
    if left.all == right.all {
        return None;
    }
    let shared = left.subject.intersection(&right.subject).count();
    let either = left.subject.union(&right.subject).count();
    if shared < 2 || shared * 100 < THRESHOLD * either {
        return None;
    }
    let substituted =
        !left.subject.is_subset(&right.subject) && !right.subject.is_subset(&left.subject);
    (left.negated != right.negated || substituted)
        .then(|| u32::try_from(shared * 100 / either).unwrap_or(100))
}

#[cfg(test)]
#[path = "likeness_tests.rs"]
mod tests;
