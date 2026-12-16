//! A chapter's opening quote: its first substantive request, short. It is
//! shown as what the person typed, never as a name for the chapter.

/// Characters a quote keeps before it is cut at a word.
const QUOTE_CHARACTERS: usize = 70;
/// A run of identifier characters this long is a pasted ID or key, not words.
const PASTED_ID: usize = 28;
/// Masking reads at most this much of a request; a quote uses its start.
const MASKED_CHARACTERS: usize = 20_000;

/// Replies that say only "go on", when they are all a short request says.
const CONFIRMATIONS: &[&str] = &[
    "sounds good",
    "go ahead",
    "keep going",
    "do it",
    "just stop",
    "wya rn",
    "yes",
    "yeah",
    "yep",
    "ok",
    "okay",
    "sure",
    "fine",
    "go",
    "continue",
    "lgtm",
    "thanks",
    "nice",
    "great",
    "perfect",
    "stop",
    "status",
    "hello",
    "hey",
    "wya",
    "y",
];

/// Whether a request says something of its own: at least four words, not
/// counting pasted IDs, and not a confirmation, a bare slash command, an
/// echoed tool name, a slash command with a few arguments (`/loop 5m keep
/// going`) or an option picked from a list.
pub fn substantive(text: &str) -> bool {
    let words = text.split_whitespace().collect::<Vec<_>>();
    let line = words.join(" ").to_lowercase();
    if words.len() <= 4 && confirmation(&line) {
        return false;
    }
    let command = words.first().is_some_and(|first| {
        first.starts_with('/') && !first.eq_ignore_ascii_case("/goal") && words.len() <= 4
    });
    let tool = words.len() == 2
        && words[0].len() > "Cron".len()
        && words[0].starts_with("Cron")
        && words
            .iter()
            .all(|word| word.chars().all(|c| c.is_alphanumeric() || c == '_'));
    let option = line.ends_with("(recommended)");
    let said = words
        .iter()
        .filter(|word| word.chars().any(char::is_alphanumeric) && !pasted(word))
        .count();
    !command && !tool && !option && said >= 4
}

/// Whether a word holds a run of identifier characters too long to be a word.
fn pasted(word: &str) -> bool {
    word.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .any(|run| run.len() >= PASTED_ID)
}

/// Whether `line` starts with a confirmation as a whole word, or is "yaaa".
fn confirmation(line: &str) -> bool {
    let whole = |rest: &str| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_');
    let stretched = line
        .strip_prefix("ya")
        .is_some_and(|rest| whole(rest.trim_start_matches('a')));
    stretched
        || CONFIRMATIONS
            .iter()
            .any(|phrase| line.strip_prefix(phrase).is_some_and(whole))
}

/// A chapter's opening quote from a request: masked first, while any credential in it
/// is whole, then pasted IDs dropped, then cut at a word to about seventy
/// characters. None when nothing is left.
pub fn quote(text: &str, mask: impl Fn(&str) -> String) -> Option<String> {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = line.strip_prefix("/goal ").unwrap_or(&line);
    let line = line.chars().take(MASKED_CHARACTERS).collect::<String>();
    let masked = mask(&line);
    let words = masked
        .split(' ')
        .filter(|word| !word.is_empty())
        .map(|word| if pasted(word) { "…" } else { word })
        .collect::<Vec<_>>()
        .join(" ");
    let quote = cut(&words);
    (!quote.is_empty() && quote != "…").then_some(quote)
}

fn cut(line: &str) -> String {
    if line.chars().count() <= QUOTE_CHARACTERS {
        return line.to_owned();
    }
    let kept = line.chars().take(QUOTE_CHARACTERS).collect::<String>();
    // A word that ends exactly at the limit is kept whole.
    if line.chars().nth(QUOTE_CHARACTERS) == Some(' ') {
        return format!("{kept}…");
    }
    let kept = kept
        .rsplit_once(' ')
        .map_or(kept.as_str(), |(words, _)| words);
    format!("{}…", kept.trim_end())
}
