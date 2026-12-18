//! Standalone runtime records; quoted examples and incomplete records survive.
use super::{Result, Work, python};

const OPEN: &str = "<side-sessions-event>";
const CLOSE: &str = "</side-sessions-event>";

fn split_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        while let Some((index, ch)) = chars.next() {
            if matches!(
                ch,
                '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'
                    ..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
            ) {
                let mut end = index + ch.len_utf8();
                if ch == '\r' && chars.peek().is_some_and(|(_, next)| *next == '\n') {
                    chars.next();
                    end += 1;
                }
                let line = &text[start..end];
                start = end;
                return Some(line);
            }
        }
        if start < text.len() {
            let line = &text[start..];
            start = text.len();
            Some(line)
        } else {
            None
        }
    })
}

fn unindent(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(' ');
    (line.len() - rest.len() <= 3).then_some(rest)
}

fn marker(line: &str) -> Option<(&str, &str)> {
    let line = unindent(line)?;
    let first = line.as_bytes().first()?;
    if !matches!(first, b'`' | b'~') {
        return None;
    }
    let length = line.bytes().take_while(|byte| byte == first).count();
    if length < 3 {
        return None;
    }
    // Python dot excludes LF; '$' also accepts exactly one final LF.
    let rest = &line[length..];
    let rest = rest.strip_suffix('\n').unwrap_or(rest);
    (!rest.contains('\n')).then_some((&line[..length], rest))
}

fn newline(line: &str) -> &str {
    &line[line.trim_end_matches(['\r', '\n']).len()..]
}

fn ending(line: &str) -> bool {
    let body = line
        .strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line);
    body.trim_end_matches([' ', '\t']).ends_with(CLOSE)
}

fn interrupted(line: &str) -> Option<&str> {
    let body = unindent(line)?;
    let rest = body
        .strip_prefix("[Request interrupted by user]")
        .or_else(|| body.strip_prefix("[Request interrupted by user for tool use]"))?;
    let rest = rest.trim_start_matches([' ', '\t']);
    matches!(rest, "" | "\n" | "\r\n").then_some(rest)
}

pub(in crate::insights) fn remove(text: &str, work: &Work<'_>) -> Result<(String, u64)> {
    work.allocation(text.len().saturating_mul(2))?;
    let mut kept = String::new();
    let mut pending = String::new();
    let mut fence: Option<(u8, usize)> = None;
    let mut invalid = false;
    let mut depth = 0_i64;
    let mut removed = 0;
    for line in split_lines(text) {
        work.check()?;
        let marker = marker(line);
        if marker.is_some() && !pending.is_empty() {
            kept.push_str(&pending);
            pending.clear();
        }
        if let Some((kind, length)) = fence {
            kept.push_str(line);
            if marker.is_some_and(|(mark, rest)| {
                mark.as_bytes()[0] == kind && mark.len() >= length && python::blank(rest)
            }) {
                fence = None;
            }
            continue;
        }
        if !pending.is_empty() {
            pending.push_str(line);
            invalid |= line.contains(OPEN);
            depth += i64::try_from(line.matches(OPEN).count()).unwrap_or(i64::MAX);
        } else if let Some((mark, _)) = marker {
            fence = Some((mark.as_bytes()[0], mark.len()));
            kept.push_str(line);
            continue;
        } else if let Some(suffix) = interrupted(line) {
            removed += 1;
            kept.push_str(suffix);
            continue;
        } else if unindent(line).is_some_and(|line| line.starts_with(OPEN)) {
            pending.push_str(line);
            let count = line.matches(OPEN).count();
            invalid = count != 1;
            depth = i64::try_from(count).unwrap_or(i64::MAX);
        } else {
            kept.push_str(line);
            continue;
        }
        if line.contains(CLOSE) {
            depth -= i64::try_from(line.matches(CLOSE).count()).unwrap_or(i64::MAX);
            if depth > 0 {
                continue;
            }
            if invalid || depth != 0 || !ending(line) {
                kept.push_str(&pending);
            } else {
                removed += 1;
                kept.push_str(newline(line));
            }
            pending.clear();
            invalid = false;
        }
    }
    kept.push_str(&pending);
    Ok((kept, removed))
}
