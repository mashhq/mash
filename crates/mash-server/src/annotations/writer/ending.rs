//! The chat's ending as the chat pass reads it: its last lines of masked
//! dialogue, with the person's last requests among them, each long line
//! kept at its start and its end, where an agent's report says what was
//! done. The outcome is judged from these and cites the one that shows it.
use mash_protocol::shared::protocol::annotations::{Line, Speaker};

/// Lines of the ending at most, the person's requests included.
pub(crate) const LINES: usize = 10;
/// Requests (the person's or a prompt's) the ending holds when the chat has
/// them, however far back.
const REQUESTS: usize = 2;
/// Chapters read back from the chat's end for its ending at most.
pub(crate) const CHAPTERS: usize = 3;
/// Characters of one line shown, half from its start and half from its end.
const LINE_CHARACTERS: usize = 700;
/// Characters the ending takes in the chat pass's input at most, with each
/// line's reference and speaker: [`LINES`] of [`LINE_CHARACTERS`] and 40.
pub(crate) const CHARACTERS: u64 = 7_400;

/// The ending's lines, oldest first, from `tail`: the last lines of the
/// chat's dialogue in order. The last [`LINES`] are kept, and when fewer
/// than [`REQUESTS`] of them are requests, the latest earlier requests take
/// the place of the oldest agent lines.
pub(crate) fn lines(tail: &[Line]) -> Vec<Line> {
    let asked = |line: &Line| line.by != Speaker::Agent;
    let start = tail.len().saturating_sub(LINES);
    let mut kept: Vec<usize> = (start..tail.len()).collect();
    let mut wanted = REQUESTS.saturating_sub(kept.iter().filter(|&&i| asked(&tail[i])).count());
    for earlier in (0..start).rev() {
        if wanted == 0 {
            break;
        }
        if asked(&tail[earlier]) {
            // Room is made by leaving out the oldest agent line kept.
            if let Some(place) = kept.iter().position(|&i| !asked(&tail[i])) {
                kept.remove(place);
            }
            kept.push(earlier);
            wanted -= 1;
        }
    }
    kept.sort_unstable();
    kept.into_iter().map(|i| tail[i].clone()).collect()
}

/// Whether `tail`, the chat's last lines, holds an ending's worth: its
/// lines and its requests.
pub(crate) fn enough(tail: &[Line]) -> bool {
    tail.len() >= LINES && tail.iter().filter(|line| line.by != Speaker::Agent).count() >= REQUESTS
}

/// A line as it is shown: at most [`LINE_CHARACTERS`], its start and its
/// end around an ellipsis when it is longer.
fn shown(text: &str) -> String {
    let length = text.chars().count();
    if length <= LINE_CHARACTERS {
        return text.to_owned();
    }
    let half = LINE_CHARACTERS / 2;
    let start: String = text.chars().take(half).collect();
    let end: String = text.chars().skip(length - half).collect();
    format!("{start} … {end}")
}

/// The ending as the chat pass's input, `e1` the oldest line, with how many
/// lines were left out before a line where some were; and each reference's
/// line.
pub(crate) fn input(lines: &[Line]) -> (serde_json::Value, Vec<(String, &Line)>) {
    let mut refs = Vec::with_capacity(lines.len());
    let mut shown_lines = Vec::with_capacity(lines.len());
    for (index, line) in lines.iter().enumerate() {
        let reference = format!("e{}", index + 1);
        let mut value =
            serde_json::json!({"ref": reference, "by": line.by, "text": shown(&line.text)});
        if let Some(before) = index.checked_sub(1).map(|i| &lines[i]) {
            let skipped = line.ordinal - before.ordinal - 1;
            if skipped > 0 {
                value["skipped_before"] = serde_json::json!(skipped);
            }
        }
        shown_lines.push(value);
        refs.push((reference, line));
    }
    (serde_json::Value::Array(shown_lines), refs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(ordinal: i64, by: Speaker, text: &str) -> Line {
        Line {
            message_id: format!("m{ordinal}"),
            ordinal,
            by,
            text: text.into(),
        }
    }

    #[test]
    fn the_ending_keeps_the_last_lines_and_the_persons_last_requests() {
        let mut tail = vec![
            line(0, Speaker::Person, "Please add the export."),
            line(1, Speaker::Person, "And make it quiet."),
        ];
        tail.extend((2..20).map(|i| line(i, Speaker::Agent, "Working on it.")));
        let kept = lines(&tail);
        assert_eq!(kept.len(), LINES);
        let ordinals: Vec<i64> = kept.iter().map(|line| line.ordinal).collect();
        assert_eq!(ordinals, [0, 1, 12, 13, 14, 15, 16, 17, 18, 19]);
        let (input, refs) = input(&kept);
        assert_eq!(input[2]["skipped_before"], 10);
        assert!(input[1].get("skipped_before").is_none());
        assert_eq!(refs[0].0, "e1");
        assert_eq!(refs[9].1.message_id, "m19");

        // A short chat is shown whole.
        assert_eq!(lines(&tail[..3]).len(), 3);
        assert!(enough(&tail));
        assert!(!enough(&tail[2..]));
    }

    #[test]
    fn a_long_line_keeps_its_start_and_its_end() {
        let text = format!("Started. {} All 34 tests passed.", "x".repeat(2_000));
        let cut = shown(&text);
        assert!(cut.starts_with("Started."), "{cut}");
        assert!(cut.ends_with("All 34 tests passed."), "{cut}");
        assert!(cut.chars().count() <= LINE_CHARACTERS + 3);
        assert_eq!(shown("short"), "short");
    }
}
