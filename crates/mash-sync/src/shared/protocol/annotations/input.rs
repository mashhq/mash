//! What an annotator reads of a chat: its dialogue, chapter by chapter,
//! within one bounded budget. Tool calls, tool output, thinking and harness
//! text are never read; every line is masked by the service before it is
//! chosen, and cut short. Within a chapter the person's own lines come
//! first, then how the agent opened and closed the chapter, then the agent's
//! answer to each of the person's lines, then the rest; a tier that does not
//! fit keeps its first and last lines before its middle ones.
use serde::{Deserialize, Serialize};

/// Characters of dialogue sent for one chat, across all its chapters: about
/// twelve thousand tokens.
pub const BUDGET: usize = 48_000;
/// Characters kept of one line the person wrote.
pub const PERSON_LINE: usize = 700;
/// Characters kept of one line an agent or a program wrote.
pub const OTHER_LINE: usize = 400;
/// What each line costs beyond its text in the request: its reference,
/// speaker and the JSON around them.
pub const LINE_OVERHEAD: usize = 30;

/// Who wrote a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    /// The person typed it.
    Person,
    /// A user-role message a program, hook, schedule or another agent wrote.
    Prompt,
    /// The coding agent's reply.
    Agent,
}

impl Speaker {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Prompt => "prompt",
            Self::Agent => "agent",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Person, Self::Prompt, Self::Agent]
            .into_iter()
            .find(|speaker| speaker.as_str() == text)
    }

    const fn limit(self) -> usize {
        match self {
            Self::Person => PERSON_LINE,
            Self::Prompt | Self::Agent => OTHER_LINE,
        }
    }
}

/// One line of dialogue, masked, on one line.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct Line {
    pub message_id: String,
    pub ordinal: i64,
    pub by: Speaker,
    pub text: String,
}

/// What is read of one chapter: its chosen lines in order, and how many of
/// its lines were left out.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Section {
    pub lines: Vec<Line>,
    pub omitted: usize,
}

/// `text` with every run of whitespace made one space.
pub fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` cut to `limit` characters, marked when it was cut.
pub fn clip(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// The characters one line of `length` characters costs.
pub fn cost(by: Speaker, length: usize) -> usize {
    length.min(by.limit()) + LINE_OVERHEAD
}

/// Choose the lines read of each chapter. `lines` are the chat's dialogue
/// in order; `chapters` are the first ordinals of its chapters in order, or
/// empty for a chat read as one. Every chapter gets an equal share of what
/// is left when it is reached.
pub fn select(lines: &[Line], chapters: &[i64], budget: usize) -> Vec<Section> {
    let starts: Vec<i64> = if chapters.is_empty() {
        vec![i64::MIN]
    } else {
        chapters.to_vec()
    };
    let mut groups: Vec<Vec<&Line>> = vec![Vec::new(); starts.len()];
    for line in lines {
        let index = starts
            .iter()
            .rposition(|start| *start <= line.ordinal)
            .unwrap_or(0);
        groups[index].push(line);
    }
    let mut remaining = budget;
    let count = groups.len();
    groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let share = remaining / (count - index);
            let (section, used) = pick(group, share);
            remaining -= used.min(remaining);
            section
        })
        .collect()
}

/// The lines of one chapter that fit `share`, and the characters they use.
fn pick(group: &[&Line], share: usize) -> (Section, usize) {
    let first_agent = group.iter().position(|line| line.by == Speaker::Agent);
    let last_agent = group.iter().rposition(|line| line.by == Speaker::Agent);
    let tier = |index: usize| -> u8 {
        let line = group[index];
        if line.by != Speaker::Agent {
            0
        } else if Some(index) == first_agent || Some(index) == last_agent {
            1
        } else if index > 0 && group[index - 1].by != Speaker::Agent {
            2
        } else {
            3
        }
    };
    let mut chosen = vec![false; group.len()];
    let mut used = 0;
    for level in 0..=3 {
        let members: Vec<usize> = (0..group.len()).filter(|&i| tier(i) == level).collect();
        for index in ends_first(&members) {
            let line = group[index];
            let spent = cost(line.by, line.text.chars().count());
            if used + spent <= share {
                chosen[index] = true;
                used += spent;
            }
        }
    }
    let lines: Vec<Line> = group
        .iter()
        .zip(&chosen)
        .filter(|(_, chosen)| **chosen)
        .map(|(line, _)| Line {
            text: clip(&line.text, line.by.limit()),
            ..(*line).clone()
        })
        .collect();
    let omitted = group.len() - lines.len();
    (Section { lines, omitted }, used)
}

/// The members in the order first, last, second, second to last, and so on.
fn ends_first(members: &[usize]) -> Vec<usize> {
    let mut order = Vec::with_capacity(members.len());
    let (mut low, mut high) = (0, members.len());
    while low < high {
        order.push(members[low]);
        low += 1;
        if low < high {
            high -= 1;
            order.push(members[high]);
        }
    }
    order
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
    fn a_short_chat_is_read_whole_and_long_lines_are_cut() {
        let long = "x".repeat(2_000);
        let lines = [
            line(0, Speaker::Person, "add a dark theme"),
            line(1, Speaker::Agent, &long),
        ];
        let sections = select(&lines, &[], BUDGET);
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].omitted, 0);
        assert_eq!(sections[0].lines[0].text, "add a dark theme");
        assert_eq!(sections[0].lines[1].text.chars().count(), OTHER_LINE + 1);
    }

    #[test]
    fn the_person_and_the_chapters_ends_are_kept_before_the_agents_middle() {
        let mut lines = Vec::new();
        for ordinal in 0..40 {
            let by = if ordinal % 10 == 0 {
                Speaker::Person
            } else {
                Speaker::Agent
            };
            lines.push(line(ordinal, by, &"word ".repeat(60)));
        }
        // Room for about seven lines.
        let sections = select(&lines, &[], 7 * (300 + LINE_OVERHEAD));
        let kept: Vec<i64> = sections[0].lines.iter().map(|line| line.ordinal).collect();
        for person in [0, 10, 20, 30] {
            assert!(kept.contains(&person), "{kept:?}");
        }
        assert!(kept.contains(&1) && kept.contains(&39), "{kept:?}");
        assert_eq!(sections[0].omitted, 40 - kept.len());
        assert!(kept.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn lines_go_to_the_chapter_they_fall_in_and_each_chapter_gets_a_share() {
        let lines: Vec<Line> = (0..30)
            .map(|ordinal| line(ordinal, Speaker::Person, &"y".repeat(500)))
            .collect();
        let sections = select(&lines, &[0, 10, 20], 3 * 4 * (500 + LINE_OVERHEAD));
        assert_eq!(sections.len(), 3);
        for (index, section) in (0_i64..).zip(&sections) {
            assert_eq!(section.lines.len(), 4, "chapter {index}");
            let range = (index * 10)..(index * 10 + 10);
            assert!(
                section
                    .lines
                    .iter()
                    .all(|line| range.contains(&line.ordinal))
            );
        }
        // What one chapter leaves goes to the next.
        let sparse = [
            line(0, Speaker::Person, "short"),
            line(10, Speaker::Person, &"z".repeat(300)),
        ];
        let sections = select(&sparse, &[0, 10], 2 * 200);
        assert_eq!(sections[1].lines.len(), 1);
    }

    #[test]
    fn clipping_and_collapsing_keep_characters_whole() {
        assert_eq!(collapse(" a\n\n b\tc "), "a b c");
        assert_eq!(clip("ééé", 2), "éé…");
        assert_eq!(clip("ab", 2), "ab");
    }
}
