//! A quote as the cited line has it. Models copy a line's words with small
//! slips: another kind of quotation mark or dash, a changed case, dropped
//! punctuation, an ellipsis for words left out, or more than was asked. When
//! the quote's letters and digits occur in that order in the line, the quote
//! kept is the line's own span holding them, so every later check finds it
//! verbatim; a quote whose words differ is left as it was, to be refused.
use mash_protocol::shared::protocol::annotations::QUOTE;
use mash_storage::records::citation;

/// The span of `line` that `quote` copies, at most [`QUOTE`]'s longest; or
/// `None` when its words are not the line's.
pub(crate) fn located<'a>(line: &'a str, quote: &str) -> Option<&'a str> {
    if let Some(found) = citation::find(line, quote) {
        return Some(clipped(found));
    }
    let letters = folded(line);
    let parts: Vec<Vec<char>> = quote
        .split(['…'])
        .flat_map(|part| part.split("..."))
        .map(|part| {
            folded(part)
                .into_iter()
                .map(|(character, _, _)| character)
                .collect()
        })
        .filter(|part: &Vec<char>| !part.is_empty())
        .collect();
    let (first, rest) = parts.split_first()?;
    if parts.iter().map(Vec::len).sum::<usize>() < QUOTE.0 {
        return None;
    }
    let (start, mut after) = find(&letters, first, 0)?;
    let first_end = letters[after - 1].2;
    let mut end = first_end;
    for part in rest {
        // Words left out and words the line lacks look alike: when a later
        // part is not found, keep the first part, which is the line's.
        let Some((_, next)) = find(&letters, part, after) else {
            end = first_end;
            break;
        };
        after = next;
        end = letters[after - 1].2;
    }
    let start = letters[start].1;
    Some(clipped(&line[start..end]))
}

/// Each letter or digit of `text`, lower case, with its byte span.
fn folded(text: &str) -> Vec<(char, usize, usize)> {
    text.char_indices()
        .filter(|(_, character)| character.is_alphanumeric())
        .flat_map(|(at, character)| {
            let end = at + character.len_utf8();
            character.to_lowercase().map(move |lower| (lower, at, end))
        })
        .collect()
}

/// Where `part` first occurs in `letters` from `from`: its first index and
/// the index after its last.
fn find(letters: &[(char, usize, usize)], part: &[char], from: usize) -> Option<(usize, usize)> {
    (from..=letters.len().checked_sub(part.len())?)
        .find(|&start| {
            letters[start..start + part.len()]
                .iter()
                .zip(part)
                .all(|((letter, _, _), wanted)| letter == wanted)
        })
        .map(|start| (start, start + part.len()))
}

/// A span on one line, cut to [`QUOTE`]'s longest at a break between
/// words. A span across a line break keeps its longest line: a quote is
/// one line of words, and one copied across lines would be refused.
fn clipped(span: &str) -> &str {
    let span = if span.contains(char::is_control) {
        span.split(char::is_control)
            .map(str::trim)
            .max_by_key(|part| part.chars().count())
            .unwrap_or(span)
    } else {
        span
    };
    if span.chars().count() <= QUOTE.1 {
        return span;
    }
    let limit = span
        .char_indices()
        .nth(QUOTE.1)
        .map_or(span.len(), |(at, _)| at);
    let cut = span[..limit]
        .rfind(char::is_whitespace)
        .filter(|&at| at > 0)
        .unwrap_or(limit);
    span[..cut].trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "Let's keep the \u{201c}quiet\u{201d} sidebar \u{2014} and ship it on Friday, after the release checks pass.";

    #[test]
    fn slips_in_punctuation_case_and_ellipses_find_the_lines_own_words() {
        // Verbatim and whitespace-only differences are found as before.
        assert_eq!(
            located(LINE, "ship it on Friday"),
            Some("ship it on Friday")
        );
        // Straight quotation marks, a hyphen for a dash, another case.
        assert_eq!(
            located(LINE, "keep the \"quiet\" sidebar - and Ship"),
            Some("keep the \u{201c}quiet\u{201d} sidebar \u{2014} and ship")
        );
        // An ellipsis for words left out spans from the first part to the last.
        assert_eq!(
            located(LINE, "keep the … ship it on Friday..."),
            Some("keep the \u{201c}quiet\u{201d} sidebar \u{2014} and ship it on Friday")
        );
        // A part the line lacks keeps the first part alone.
        assert_eq!(
            located(LINE, "ship it on Friday … deploy on Monday"),
            Some("ship it on Friday")
        );
        // Words the line does not hold are not found.
        assert_eq!(located(LINE, "ship it on Monday"), None);
        assert_eq!(located(LINE, "…"), None);
        assert_eq!(located(LINE, "a."), None);
    }

    #[test]
    fn a_quote_copied_across_a_line_break_keeps_its_longest_line() {
        let line = "Done.\nAll 34 upload tests passed on the second run.\nNext?";
        assert_eq!(
            located(line, "Done. All 34 upload tests passed on the second run."),
            Some("All 34 upload tests passed on the second run.")
        );
    }

    #[test]
    fn a_quote_longer_than_allowed_is_cut_at_a_word() {
        let line = "word ".repeat(60);
        let quote = line.trim_end();
        let kept = located(&line, quote).unwrap();
        assert!(kept.chars().count() <= QUOTE.1, "{}", kept.len());
        assert!(kept.ends_with("word"));
        assert!(line.contains(kept));
    }
}
