//! Finding a cited quote in its message, and the refusals that name which
//! evidence item a record change could not verify.
use crate::{AppError, ErrorKind};

/// The span of `content` that `quote` cites: the quote itself where it
/// occurs verbatim, else the first span whose words match the quote's with
/// each run of whitespace, line breaks included, read as one break. Nothing
/// else is forgiven: letters, case and punctuation must match exactly, and a
/// break in the quote needs one in the message. The span is the message's
/// own text, so a check that reads the stored quote finds it verbatim.
pub fn find<'a>(content: &'a str, quote: &str) -> Option<&'a str> {
    if let Some(start) = content.find(quote) {
        return Some(&content[start..start + quote.len()]);
    }
    let mut words = quote.split_whitespace();
    let first = words.next()?;
    let rest: Vec<&str> = words.collect();
    content.match_indices(first).find_map(|(start, _)| {
        let mut end = start + first.len();
        for word in &rest {
            let gap = content[end..]
                .char_indices()
                .find(|(_, character)| !character.is_whitespace())
                .map_or(content.len() - end, |(offset, _)| offset);
            if gap == 0 || !content[end + gap..].starts_with(word) {
                return None;
            }
            end += gap + word.len();
        }
        Some(&content[start..end])
    })
}

/// The words a quote's message must contain, for narrowing the messages
/// worth checking with [`find`]. At most `limit` of them; none for a quote
/// without whitespace, which only an exact match can cite.
pub fn words(quote: &str, limit: usize) -> Vec<&str> {
    let mut words: Vec<&str> = quote.split_whitespace().collect();
    if words.len() < 2 {
        return Vec::new();
    }
    words.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    words.dedup();
    words.truncate(limit);
    words
}

/// Why one evidence item could not support a record change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// No chat in this machine's history is the cited session yet.
    SessionNotIndexed,
    /// The cited session is in history, but none of its messages there
    /// holds the quote.
    QuoteNotInSession,
    /// The cited message is not in this machine's history.
    MessageMissing,
    /// The cited message does not hold the quote.
    QuoteNotInMessage,
    /// The cited message differs from the fingerprint the caller read.
    MessageChanged,
    /// The cited message is outside the record's scope.
    OutsideScope,
}

const PROBLEMS: [Problem; 6] = [
    Problem::SessionNotIndexed,
    Problem::QuoteNotInSession,
    Problem::MessageMissing,
    Problem::QuoteNotInMessage,
    Problem::MessageChanged,
    Problem::OutsideScope,
];

impl Problem {
    const fn text(self) -> &'static str {
        match self {
            Self::SessionNotIndexed => "the cited session is not in this machine's history yet",
            Self::QuoteNotInSession => {
                "no message of the cited session in history holds the quote (an endorsement must quote the person's own message); copy the exact words of one message"
            }
            Self::MessageMissing => "the cited message is not in this machine's history",
            Self::QuoteNotInMessage => {
                "the quote is not in the cited message; copy its exact words (line breaks and repeated spaces may differ, nothing else)"
            }
            Self::MessageChanged => {
                "the cited message changed since its fingerprint was read; read it again"
            }
            Self::OutsideScope => "the cited message is outside the record's scope",
        }
    }

    const fn kind(self) -> ErrorKind {
        match self {
            Self::MessageChanged => ErrorKind::Conflict,
            _ => ErrorKind::Usage,
        }
    }
}

/// One evidence item, numbered from 1 in the order given, and its problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub item: usize,
    pub problem: Problem,
}

impl Refusal {
    /// `index` counts from 0, as the evidence list does.
    pub const fn new(index: usize, problem: Problem) -> Self {
        Self {
            item: index + 1,
            problem,
        }
    }

    pub fn error(self) -> AppError {
        let message = format!("evidence {}: {}", self.item, self.problem.text());
        match self.problem.kind() {
            ErrorKind::Conflict => super::conflict(&message),
            _ => AppError::usage(message),
        }
    }

    /// The refusal an error states, recognized only in the exact form
    /// [`Refusal::error`] writes, so a client can rebuild it from its own
    /// text rather than forward a service's words.
    pub fn read(error: &AppError) -> Option<Self> {
        let rest = error.error.message.strip_prefix("evidence ")?;
        let (item, text) = rest.split_once(": ")?;
        if item.starts_with('0') || item.len() > 2 {
            return None;
        }
        let item: usize = item.parse().ok()?;
        let problem = PROBLEMS
            .into_iter()
            .find(|problem| problem.text() == text && problem.kind() == error.error.kind)?;
        (1..=16).contains(&item).then_some(Self { item, problem })
    }

    /// The cited session's message may simply not be published yet: the
    /// session is new to history, or its latest messages are.
    pub const fn unpublished(self) -> bool {
        matches!(
            self.problem,
            Problem::SessionNotIndexed | Problem::QuoteNotInSession
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_match_verbatim_or_across_line_breaks_and_space_runs_only() {
        let content = "We should delegate some\nof the review.  Then  merge.";
        assert_eq!(find(content, "delegate some"), Some("delegate some"));
        assert_eq!(
            find(content, "delegate some of the review"),
            Some("delegate some\nof the review")
        );
        assert_eq!(
            find(content, "review. Then merge."),
            Some("review.  Then  merge.")
        );
        assert_eq!(find(content, " delegate  some\n"), Some("delegate some"));
        // Words, case and punctuation stay strict, and a break needs a break.
        assert_eq!(find(content, "delegate some of the reveiw"), None);
        assert_eq!(find(content, "Delegate some of"), None);
        assert_eq!(find(content, "review Then merge"), None);
        assert_eq!(find(content, "delegatesome"), None);
        assert_eq!(find(content, "somenof"), None);
        assert_eq!(find(content, "   "), None);
        // A later span matches when an earlier start does not continue.
        assert_eq!(find("a b\na  c", "a c"), Some("a  c"));
        assert_eq!(find("noosy here", "nosy here"), None);
    }

    #[test]
    fn quote_words_narrow_only_quotes_that_can_differ_in_whitespace() {
        assert_eq!(words("single", 8), Vec::<&str>::new());
        assert_eq!(words("of the of review", 2), vec!["review", "the"]);
    }

    #[test]
    fn refusals_round_trip_only_in_their_own_form() {
        for problem in PROBLEMS {
            let refusal = Refusal::new(2, problem);
            let error = refusal.error();
            assert!(error.error.message.starts_with("evidence 3: "));
            assert_eq!(Refusal::read(&error), Some(refusal));
        }
        let error = Refusal::new(0, Problem::QuoteNotInMessage).error();
        assert_eq!(error.error.kind, ErrorKind::Usage);
        let copy = |message: String, kind| AppError::new(2, kind, message, false);
        let changed = copy(
            format!("{} and more", error.error.message),
            ErrorKind::Usage,
        );
        assert_eq!(Refusal::read(&changed), None);
        let kind = copy(error.error.message.clone(), ErrorKind::Conflict);
        assert_eq!(Refusal::read(&kind), None);
        for item in ["0", "17", "01", "999"] {
            let numbered = copy(error.error.message.replacen('1', item, 1), ErrorKind::Usage);
            assert_eq!(Refusal::read(&numbered), None, "{item}");
        }
        assert!(Refusal::new(0, Problem::SessionNotIndexed).unpublished());
        assert!(Refusal::new(0, Problem::QuoteNotInSession).unpublished());
        assert!(!Refusal::new(0, Problem::QuoteNotInMessage).unpublished());
    }
}
