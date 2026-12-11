//! The fixed list of topic icons: what a memory record or an item of Your
//! month is about, as one of a few dozen glyphs the dashboard draws on a tile.
//!
//! `topic_icons.json` beside this file is the list's one source: each name
//! with its label, its group and the words the nearest-label match reads.
//! The variants here, the Python runtime's names
//! (`insights/src/mash/insights/reflection/icons.py`) and the dashboard's
//! glyphs (`dashboard/src/lib/topicIcons.ts`) are each tested against it.
//!
//! Agents send these names once a release has them, so the list only grows:
//! never remove or rename one. A name this build does not know reads as
//! [`TopicIcon::Unknown`], which is never written and never sent.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const LIST: &str = include_str!("topic_icons.json");

macro_rules! topic_icons {
    ($($variant:ident => $name:literal,)+) => {
        /// What something is about, from the fixed list of topic icons.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
        pub enum TopicIcon {
            $(#[serde(rename = $name)] $variant,)+
            /// A name a newer Mash wrote. Read, never written.
            #[serde(other)]
            #[schemars(skip)]
            Unknown,
        }

        impl TopicIcon {
            /// Every icon of the list, in its order.
            pub const ALL: &[Self] = &[$(Self::$variant,)+];

            /// The name agents send and Mash stores.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                    Self::Unknown => "unknown",
                }
            }
        }
    };
}

topic_icons! {
    Database => "database",
    HardDrives => "hard-drives",
    Table => "table",
    CloudArrowUp => "cloud-arrow-up",
    Archive => "archive",
    Lock => "lock",
    Key => "key",
    ShieldCheck => "shield-check",
    Rocket => "rocket",
    GitBranch => "git-branch",
    GitCommit => "git-commit",
    TerminalWindow => "terminal-window",
    Bell => "bell",
    Flag => "flag",
    ArrowsClockwise => "arrows-clockwise",
    Wrench => "wrench",
    PaintBrush => "paint-brush",
    Layout => "layout",
    DeviceMobile => "device-mobile",
    ChartBar => "chart-bar",
    SlidersHorizontal => "sliders-horizontal",
    TestTube => "test-tube",
    Bug => "bug",
    CheckCircle => "check-circle",
    Lightning => "lightning",
    Gauge => "gauge",
    Heartbeat => "heartbeat",
    MagnifyingGlass => "magnifying-glass",
    Funnel => "funnel",
    BookOpen => "book-open",
    PencilSimple => "pencil-simple",
    ChatText => "chat-text",
    Users => "users",
    Handshake => "handshake",
    ListChecks => "list-checks",
    Question => "question",
    CreditCard => "credit-card",
    Receipt => "receipt",
    Clock => "clock",
    CalendarBlank => "calendar-blank",
    Hourglass => "hourglass",
    Moon => "moon",
    Globe => "globe",
    PlugsConnected => "plugs-connected",
    Package => "package",
    Code => "code",
    Broom => "broom",
    EnvelopeSimple => "envelope-simple",
    DotsThreeCircle => "dots-three-circle",
}

#[derive(Deserialize)]
struct List {
    icons: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    label: String,
    hint: String,
}

fn list() -> &'static [Entry] {
    static READ: OnceLock<Vec<Entry>> = OnceLock::new();
    READ.get_or_init(|| {
        serde_json::from_str::<List>(LIST).map_or_else(|_| Vec::new(), |list| list.icons)
    })
}

impl TopicIcon {
    fn entry(self) -> Option<&'static Entry> {
        list().iter().find(|entry| entry.name == self.name())
    }

    /// The word shown with the icon, such as `Deploy` for `rocket`.
    pub fn label(self) -> &'static str {
        self.entry().map_or("Other", |entry| entry.label.as_str())
    }

    /// The label with the words that describe it, for matching text to it.
    pub fn description(self) -> String {
        self.entry().map_or_else(String::new, |entry| {
            format!("{}: {}", entry.label, entry.hint)
        })
    }

    /// Whether this is an icon of the list, and so may be written.
    pub const fn known(self) -> bool {
        !matches!(self, Self::Unknown)
    }

    /// For `skip_serializing_if`: nothing chosen, or a name this build does
    /// not know, which is left out instead of being passed on as `unknown`.
    pub fn unset(icon: &Option<Self>) -> bool {
        !(*icon).is_some_and(Self::known)
    }

    /// The names of the list, comma-separated, for a refusal or instructions.
    pub fn names() -> String {
        let names: Vec<&str> = Self::ALL.iter().map(|icon| icon.name()).collect();
        names.join(", ")
    }

    /// Refuse a name outside the list; `field` names where it was given.
    pub fn check(icon: Option<Self>, field: &str) -> Result<(), crate::AppError> {
        if icon.is_some_and(|icon| !icon.known()) {
            return Err(crate::AppError::usage(format!(
                "{field} must be one of the topic icons: {}",
                Self::names()
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variants_are_the_shared_list_in_its_order() {
        let listed: Vec<&str> = list().iter().map(|entry| entry.name.as_str()).collect();
        let variants: Vec<&str> = TopicIcon::ALL.iter().map(|icon| icon.name()).collect();
        assert_eq!(variants, listed);
        assert_eq!(variants.len(), 49);
        for icon in TopicIcon::ALL {
            assert!(!icon.label().is_empty() && icon.description().contains(": "));
            let named = serde_json::to_value(icon).expect("serialize");
            assert_eq!(named, icon.name());
            assert_eq!(
                serde_json::from_value::<TopicIcon>(named).expect("read"),
                *icon
            );
        }
    }

    #[test]
    fn a_name_outside_the_list_reads_as_unknown_and_is_never_written() {
        let read: TopicIcon = serde_json::from_str("\"sparkle\"").expect("read");
        assert_eq!(read, TopicIcon::Unknown);
        assert!(TopicIcon::unset(&Some(read)) && TopicIcon::unset(&None));
        assert!(!TopicIcon::unset(&Some(TopicIcon::Rocket)));
        assert!(TopicIcon::check(Some(read), "icon").is_err());
        assert!(TopicIcon::check(Some(TopicIcon::Rocket), "icon").is_ok());
        assert!(TopicIcon::check(None, "icon").is_ok());
        let schema = serde_json::to_string(&schemars::schema_for!(TopicIcon)).expect("schema");
        assert!(schema.contains("rocket") && !schema.contains("unknown"));
    }
}
