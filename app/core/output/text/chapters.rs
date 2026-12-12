//! A chat's chapters as `view` lists them: one line each, with the message
//! range to read and the person's opening request quoted, and the summary
//! and names Mashy wrote when the person pressed Summarize.
use super::{line, safe, time};
use crate::search_results::MatchChapter;
use crate::shared::protocol::chapters::{ChapterBasis, ChapterUnit, ChatChapters};

/// The chapter a search match falls in, when the service held its chat's
/// chapters: its position, start and first message, and the name Mashy
/// wrote for it if the person pressed Summarize.
pub(super) fn placed(out: &mut String, value: Option<&MatchChapter>) {
    let Some(value) = value else {
        return;
    };
    let mut entry = format!(
        "  Chapter {} of {} · from {} · started {}",
        value.number,
        value.count,
        safe(&value.message_id),
        time(value.started_at)
    );
    if let Some(title) = &value.title {
        entry.push_str(" · ");
        entry.push_str(&safe(title));
    }
    line(out, &entry);
}

pub(super) fn outline(out: &mut String, value: &ChatChapters) {
    let basis = match value.basis {
        ChapterBasis::Similarity => "pauses and changes of subject",
        ChapterBasis::Pauses => "pauses only",
    };
    line(
        out,
        &format!(
            "Chapters: {} places this chat moved on ({basis}); not a complete outline",
            value.chapters.len()
        ),
    );
    if let Some(notice) = &value.notice {
        line(out, &format!("Chapters notice: {}", safe(notice)));
    }
    if let Some(summary) = &value.summary {
        line(
            out,
            &format!("Summary (written by Mashy): {}", safe(summary)),
        );
    }
    for (number, chapter) in value.chapters.iter().enumerate() {
        let size = match (value.unit, chapter.turns) {
            (ChapterUnit::Turns, Some(turns)) => format!("{turns} turns"),
            _ => format!("{} messages", chapter.messages),
        };
        let mut entry = format!(
            "  {}. ordinals {}–{} · {size} · from {}",
            number + 1,
            chapter.first_ordinal,
            chapter.last_ordinal,
            safe(&chapter.message_id)
        );
        if let Some(title) = &chapter.title {
            entry.push_str(" · ");
            entry.push_str(&safe(title));
        }
        if let Some(description) = &chapter.description {
            entry.push_str(" — ");
            entry.push_str(&safe(description));
        }
        if let Some(opening) = &chapter.opening {
            entry.push_str(" · opened with “");
            entry.push_str(&safe(opening));
            entry.push('”');
        }
        line(out, &entry);
    }
}

#[cfg(test)]
mod tests {
    use super::outline;
    use crate::shared::protocol::chapters::{
        Chapter, ChapterBasis, ChapterBoundary, ChapterUnit, ChatChapters,
    };

    #[test]
    fn view_lists_each_chapter_with_its_range_and_quoted_opening() {
        let chapter = |first: i64, last: i64, opening: Option<&str>| Chapter {
            description: None,
            message_id: format!("m{first}"),
            first_ordinal: first,
            last_ordinal: last,
            messages: u64::try_from(last - first + 1).unwrap(),
            turns: Some(6),
            started_at: None,
            boundary: ChapterBoundary::Shift,
            opening: opening.map(str::to_owned),
            title: None,
        };
        let mut out = String::new();
        outline(
            &mut out,
            &ChatChapters {
                chat_id: "chat".into(),
                unit: ChapterUnit::Turns,
                basis: ChapterBasis::Pauses,
                notice: Some("pauses alone".into()),
                summary: None,
                chapters: vec![chapter(0, 11, None), chapter(12, 30, Some("ship it"))],
            },
        );
        assert_eq!(
            out,
            "Chapters: 2 places this chat moved on (pauses only); not a complete outline\n\
             Chapters notice: pauses alone\n  \
             1. ordinals 0–11 · 6 turns · from m0\n  \
             2. ordinals 12–30 · 6 turns · from m12 · opened with “ship it”\n"
        );
    }

    #[test]
    fn view_shows_mashys_summary_and_names_when_they_were_written() {
        let named = Chapter {
            message_id: "m0".into(),
            first_ordinal: 0,
            last_ordinal: 9,
            messages: 10,
            turns: Some(4),
            started_at: None,
            boundary: ChapterBoundary::Start,
            opening: Some("add cargo deny".into()),
            title: Some("Adding cargo-deny".into()),
            description: Some("Set up the licence and advisory checks.".into()),
        };
        let mut out = String::new();
        outline(
            &mut out,
            &ChatChapters {
                chat_id: "chat".into(),
                unit: ChapterUnit::Turns,
                basis: ChapterBasis::Similarity,
                notice: None,
                summary: Some("Set up supply-chain checks.".into()),
                chapters: vec![named],
            },
        );
        assert_eq!(
            out,
            "Chapters: 1 places this chat moved on (pauses and changes of subject); not a complete outline\n\
             Summary (written by Mashy): Set up supply-chain checks.\n  \
             1. ordinals 0–9 · 4 turns · from m0 · Adding cargo-deny — Set up the licence and advisory checks. · opened with “add cargo deny”\n"
        );
    }

    #[test]
    fn a_search_match_names_its_chapter_by_position_or_by_mashys_title() {
        let mut chapter = crate::search_results::MatchChapter {
            number: 3,
            count: 8,
            message_id: "m40".into(),
            started_at: Some(1_765_289_400_000),
            title: None,
        };
        let mut out = String::new();
        super::placed(&mut out, None);
        super::placed(&mut out, Some(&chapter));
        chapter.title = Some("Adding cargo-deny".into());
        super::placed(&mut out, Some(&chapter));
        assert_eq!(
            out,
            "  Chapter 3 of 8 · from m40 · started 2025-12-09T14:10Z\n  \
             Chapter 3 of 8 · from m40 · started 2025-12-09T14:10Z · Adding cargo-deny\n"
        );
    }
}
