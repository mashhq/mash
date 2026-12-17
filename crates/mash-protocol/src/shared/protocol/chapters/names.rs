//! The summary and chapter names a model writes for a chat (the service's
//! annotator, or Mashy for an older dashboard's Summarize), and the checks
//! every writer and the service apply to them. A
//! name belongs to a chapter by its boundaries (first message, last ordinal
//! and size), and the summary to every chapter's boundaries at once, so a
//! chat that grows keeps the names of the chapters that did not change.
use super::Chapter;
use serde::{Deserialize, Serialize};

/// Characters of a chapter title.
pub const TITLE: (usize, usize) = (3, 60);
/// Characters of a chapter's one-line description.
pub const DESCRIPTION: (usize, usize) = (10, 160);
/// Characters of the chat's one-paragraph summary.
pub const SUMMARY: (usize, usize) = (40, 900);

/// Keep a chat's summary and the names of all its chapters. Every chapter
/// the service finds now is named, in order, and nothing else is.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ChapterNamesRequest")]
pub struct ChapterNames {
    pub node_id: String,
    pub chat_id: String,
    pub summary: String,
    pub chapters: Vec<ChapterName>,
}

/// One chapter's name, with the boundaries it was written for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChapterName {
    pub message_id: String,
    pub last_ordinal: i64,
    pub messages: u64,
    pub title: String,
    pub description: String,
}

impl ChapterName {
    /// Whether this name was written for `chapter` as it is now.
    pub fn names(&self, chapter: &Chapter) -> bool {
        self.message_id == chapter.message_id
            && self.last_ordinal == chapter.last_ordinal
            && self.messages == chapter.messages
    }
}

/// A digest of every chapter's boundaries: what a summary was written for.
pub fn outline_digest(chapters: &[Chapter]) -> String {
    let mut hasher = blake3::Hasher::new();
    for chapter in chapters {
        hasher.update(chapter.message_id.as_bytes());
        hasher.update(&[0]);
        hasher.update(chapter.last_ordinal.to_string().as_bytes());
        hasher.update(&[0]);
        hasher.update(chapter.messages.to_string().as_bytes());
        hasher.update(b"\n");
    }
    hasher.finalize().to_hex().to_string()
}

/// What is wrong with one written text, named by `field`: its length out of
/// `bounds`, or anything but plain text on one line.
pub fn check_text(field: &str, text: &str, bounds: (usize, usize)) -> Option<String> {
    let count = text.chars().count();
    let (least, most) = bounds;
    if text.trim() != text {
        return Some(format!("{field}: remove the spaces around it."));
    }
    if count < least || count > most {
        return Some(format!(
            "{field}: write {least} to {most} characters; it has {count}."
        ));
    }
    if text.chars().any(char::is_control) {
        return Some(format!("{field}: write one line, with no line breaks."));
    }
    let markup = text.contains(['<', '>', '`', '|'])
        || text.contains("**")
        || text.contains("__")
        || text.contains("](")
        || text.starts_with(['#', '*', '-', '>'])
        || text.contains("://");
    markup.then(|| format!("{field}: write plain text, with no markup, links or HTML."))
}

/// Every problem with a summary and its chapter names, one a line, named as
/// `summary` and `chapters[N].title` / `.description` with N counted from 1.
pub fn check_names<'a>(
    summary: &str,
    names: impl IntoIterator<Item = (usize, &'a str, &'a str)>,
) -> Vec<String> {
    let mut problems = Vec::new();
    problems.extend(check_text("summary", summary, SUMMARY));
    for (number, title, description) in names {
        problems.extend(check_text(
            &format!("chapters[{number}].title"),
            title,
            TITLE,
        ));
        problems.extend(check_text(
            &format!("chapters[{number}].description"),
            description,
            DESCRIPTION,
        ));
    }
    problems
}

/// Every place a summary and its chapter names state anyone's gender, named
/// as [`check_names`] names them: the rule every Summarize prompt states.
pub fn check_wording<'a>(
    summary: &str,
    names: impl IntoIterator<Item = (usize, &'a str, &'a str)>,
) -> Vec<String> {
    let gendered = super::super::wording::gendered;
    let mut problems: Vec<String> = gendered("summary", summary).into_iter().collect();
    for (number, title, description) in names {
        problems.extend(gendered(&format!("chapters[{number}].title"), title));
        problems.extend(gendered(
            &format!("chapters[{number}].description"),
            description,
        ));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_short_text_passes_and_everything_else_is_named() {
        assert_eq!(check_text("t", "Adding cargo-deny", TITLE), None);
        assert_eq!(check_text("t", "Fix PR #328 review", TITLE), None);
        for bad in [
            "ab",
            " Padded",
            "Two\nlines",
            "**Bold** title",
            "# Heading",
            "- bullet",
            "See [docs](x)",
            "Open https://example.com",
            "<b>html</b>",
            "Use `code`",
            &"x".repeat(61),
        ] {
            assert!(check_text("t", bad, TITLE).is_some(), "{bad:?}");
        }
    }

    #[test]
    fn problems_name_their_fields() {
        let found = check_names("short", [(2, "OK title", "no")]);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].starts_with("summary:"));
        assert!(found[1].starts_with("chapters[2].description:"));
    }

    #[test]
    fn names_that_state_a_gender_are_named() {
        let found = check_wording(
            "The person asked for the export.",
            [(1, "Fixing her sidebar", "The agent fixed the sidebar.")],
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("chapters[1].title:"));
    }

    #[test]
    fn the_outline_digest_follows_every_boundary() {
        let chapter = |id: &str, last, messages| Chapter {
            message_id: id.into(),
            first_ordinal: 0,
            last_ordinal: last,
            messages,
            turns: None,
            started_at: None,
            boundary: super::super::ChapterBoundary::Start,
            opening: Some("ignored".into()),
            title: None,
            description: None,
        };
        let base = outline_digest(&[chapter("a", 4, 5), chapter("b", 9, 5)]);
        assert_eq!(base.len(), 64);
        assert_eq!(
            base,
            outline_digest(&[chapter("a", 4, 5), chapter("b", 9, 5)])
        );
        assert_ne!(
            base,
            outline_digest(&[chapter("a", 4, 5), chapter("b", 10, 6)])
        );
        assert_ne!(base, outline_digest(&[chapter("a", 4, 5)]));
    }
}
