//! Who put a message on the person's side of a chat. Agents store their own
//! text there too, as user-role records: hook output, task notifications,
//! another session's message. Adapters decide the origin from what the
//! provider recorded, never from guesses about the text, and leave everything
//! else to the person.
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum MessageOrigin {
    /// Typed by the person, and every message no recorded evidence attributes
    /// to anything else. Messages in other roles keep this value.
    #[default]
    Person,
    /// The agent application wrote it itself: hook feedback, skill and command
    /// text, host reminders, compaction summaries and interruption markers.
    Harness,
    /// A background task the agent started reported back.
    Notification,
    /// Another agent session sent it.
    Agent,
    /// A program sent it through the agent's SDK or headless mode.
    Program,
    /// A scheduled task started the turn.
    Schedule,
}

impl MessageOrigin {
    pub const ALL: [Self; 6] = [
        Self::Person,
        Self::Harness,
        Self::Notification,
        Self::Agent,
        Self::Program,
        Self::Schedule,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Person => "person",
            Self::Harness => "harness",
            Self::Notification => "notification",
            Self::Agent => "agent",
            Self::Program => "program",
            Self::Schedule => "schedule",
        }
    }

    pub const fn is_person(&self) -> bool {
        matches!(self, Self::Person)
    }

    /// The stored name; anything else is not an origin this build wrote.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|origin| origin.as_str() == value)
    }
}

#[cfg(test)]
mod tests {
    use super::MessageOrigin;

    #[test]
    fn stored_names_round_trip_and_match_serde() {
        for origin in MessageOrigin::ALL {
            assert_eq!(MessageOrigin::parse(origin.as_str()), Some(origin));
            assert_eq!(
                serde_json::to_value(origin).unwrap(),
                serde_json::json!(origin.as_str())
            );
        }
        assert_eq!(MessageOrigin::parse("Person"), None);
        assert_eq!(MessageOrigin::default(), MessageOrigin::Person);
    }
}
