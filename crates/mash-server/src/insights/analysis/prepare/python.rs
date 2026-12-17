//! The Python 3.12 text primitives needed by preparation, not locale rules.
pub(in crate::insights::analysis) fn space(ch: char) -> bool {
    ch.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&ch)
}

pub(super) fn blank(text: &str) -> bool {
    text.chars().all(space)
}

pub(super) fn normalized(text: &str) -> String {
    text.split(space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
