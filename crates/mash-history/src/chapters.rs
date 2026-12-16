//! Chapters: the places a long chat moved on, found without a model.
//!
//! The units are the person's turns. A turn the person did not start (a
//! notification, another session's message, a turn the assistant started) is
//! folded into the turn before it, and does not count as the person being
//! there. A pause of four hours or more since the person's own turn ended
//! starts a chapter. Inside the rest, a chapter starts where the meaning of
//! the two turns on either side differs most from the chat's own usual
//! similarity, read from the message vectors the search index already holds.
//! A chat that is one or two long agent runs is divided by the agent's own
//! messages instead. The rules and their numbers were tuned against blind
//! labels in mashhq/mash#328; see "Chapters" in
//! docs/internal/search-reference.md.
use crate::role::Role;

mod breaks;
mod quotes;
mod units;
pub use quotes::{quote, substantive};

#[cfg(test)]
mod properties;
#[cfg(test)]
mod tests;

/// One stored message, as chapters need it.
#[derive(Clone, Debug)]
pub struct Message {
    pub id: String,
    pub ordinal: i64,
    pub role: Role,
    /// The person put it there, rather than the agent's application, a
    /// notification, another session or a program.
    pub person: bool,
    pub dialogue: bool,
    /// What the person typed, for a person's message; empty otherwise.
    pub text: String,
    /// Milliseconds since the epoch.
    pub created_at: Option<i64>,
    pub turn: Option<String>,
    /// The message it follows: none when it simply follows the one before.
    pub parent: Option<String>,
    /// The message's stored search vector, when the index has one.
    pub vector: Option<Vec<f64>>,
}

impl Message {
    /// A message the person typed that starts a turn of their own.
    fn request(&self) -> bool {
        self.role == Role::User && self.person && self.dialogue && !self.text.trim().is_empty()
    }
}

/// What a chat's chapters divide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// The person's turns.
    Turns,
    /// The agent's messages in a chat that is one or two long agent runs.
    Messages,
}

/// What started a chapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Boundary {
    /// The start of the chat.
    Start,
    /// The person came back after a long pause.
    Pause,
    /// The conversation's subject moved.
    Shift,
}

/// One chapter: a run of the chat's messages in ordinal order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// Index of its first message in the ordered messages.
    pub first: usize,
    /// Index of its last message.
    pub last: usize,
    /// Turns it holds, in turn chapters.
    pub turns: Option<usize>,
    pub boundary: Boundary,
    /// Its first substantive request, quoted beneath its place in the chat.
    /// Nothing without a model names a chapter.
    pub opening: Option<usize>,
}

/// A chat's chapters. Empty when the chat is too short or one chapter long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outline {
    pub unit: Unit,
    /// Long enough for chapters, whether or not any were found.
    pub eligible: bool,
    pub chapters: Vec<Span>,
}

/// Divide `messages`, given in ordinal order, into chapters.
pub fn detect(messages: &[Message]) -> Outline {
    let turns = units::turns(messages);
    let (unit, units, rules) = if turns.len() >= breaks::ELIGIBLE_TURNS {
        (Unit::Turns, turns, breaks::TURNS)
    } else if turns.len() <= breaks::RUN_TURNS
        && messages
            .iter()
            .filter(|message| message.role == Role::Assistant && message.dialogue)
            .count()
            >= breaks::RUN_MESSAGES
    {
        (Unit::Messages, units::messages(messages), breaks::MESSAGES)
    } else {
        return Outline {
            unit: Unit::Turns,
            eligible: false,
            chapters: Vec::new(),
        };
    };
    let cuts = breaks::cuts(&units, &rules);
    if cuts.is_empty() {
        return Outline {
            unit,
            eligible: true,
            chapters: Vec::new(),
        };
    }
    let mut starts = vec![(0, Boundary::Start)];
    starts.extend(cuts);
    let chapters = starts
        .iter()
        .enumerate()
        .map(|(position, &(at, boundary))| {
            let end = starts.get(position + 1).map_or(units.len(), |next| next.0);
            let first = if position == 0 { 0 } else { units[at].first };
            let last = starts
                .get(position + 1)
                .map_or(messages.len(), |next| units[next.0].first)
                - 1;
            Span {
                first,
                last,
                turns: (unit == Unit::Turns).then_some(end - at),
                boundary,
                opening: units[at..end].iter().find_map(|unit| unit.opening),
            }
        })
        .collect();
    Outline {
        unit,
        eligible: true,
        chapters,
    }
}
