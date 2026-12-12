//! Who is reading history through the Mash service, as a request says: the
//! kind of program, its name and version, and the calling agent's own ID for
//! the chat it reads from. The service keeps them in its usage log.
//!
//! Every part is optional. A client that sends none, such as a Mash from
//! before the usage log, is served exactly as before and recorded without
//! them, so the headers need no protocol version. A value the service cannot
//! read is ignored, never refused.
use serde::{Deserialize, Serialize};

/// The kind of program making the request: `mcp`, `cli`, `dashboard`,
/// `raycast`, `desktop`, `hook` (an agent hook of Mash's plugin), or another
/// short name.
pub const KIND_HEADER: &str = "x-mash-caller";
/// The program's own name, such as an MCP client's `claude-code`.
pub const CLIENT_HEADER: &str = "x-mash-client";
/// That program's version.
pub const CLIENT_VERSION_HEADER: &str = "x-mash-client-version";
/// The calling agent's ID for its session: the chat the request serves.
pub const SESSION_HEADER: &str = "x-mash-caller-session";
/// The local usage call this request belongs to; not an authentication value.
pub const CALL_HEADER: &str = "x-mash-call";

/// The longest value any of these headers may carry.
pub const MAX_VALUE: usize = 128;

/// The kind of program reading history. Kinds this build does not know are
/// kept as they were named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Kind {
    Mcp,
    Cli,
    Dashboard,
    Raycast,
    Desktop,
    /// A hook of Mash's own agent plugin, reading on the agent's behalf
    /// rather than at a person's or the agent's request.
    Hook,
    Other(String),
}

impl Kind {
    /// Whether a program name is one of Mash's own plugin hooks, which name
    /// themselves `mash-…-hook` (`mash-file-hook`, `mash-recall-hook`).
    #[must_use]
    pub fn hook_name(name: &str) -> bool {
        name.starts_with("mash-") && name.ends_with("-hook")
    }

    /// The kind a header or an environment variable names. A name that is
    /// empty, too long or not a lowercase word (`a`-`z`, digits, `-`) names
    /// no kind.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim().to_ascii_lowercase();
        let word = !value.is_empty()
            && value.len() <= 32
            && value
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        word.then(|| Self::from(value))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Mcp => "mcp",
            Self::Cli => "cli",
            Self::Dashboard => "dashboard",
            Self::Raycast => "raycast",
            Self::Desktop => "desktop",
            Self::Hook => "hook",
            Self::Other(name) => name,
        }
    }
}

impl From<String> for Kind {
    fn from(value: String) -> Self {
        match value.as_str() {
            "mcp" => Self::Mcp,
            "cli" => Self::Cli,
            "dashboard" => Self::Dashboard,
            "raycast" => Self::Raycast,
            "desktop" => Self::Desktop,
            "hook" => Self::Hook,
            _ => Self::Other(value),
        }
    }
}

impl From<Kind> for String {
    fn from(kind: Kind) -> Self {
        kind.as_str().to_owned()
    }
}

/// What a request says about its caller.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caller {
    pub kind: Option<Kind>,
    pub client: Option<String>,
    pub client_version: Option<String>,
    pub session: Option<String>,
    pub call_id: Option<String>,
}

impl Caller {
    /// The headers this caller sends, each only when it is known and fits.
    #[must_use]
    pub fn headers(&self) -> Vec<(&'static str, String)> {
        [
            (
                KIND_HEADER,
                self.kind.as_ref().map(|kind| kind.as_str().to_owned()),
            ),
            (CLIENT_HEADER, self.client.clone()),
            (CLIENT_VERSION_HEADER, self.client_version.clone()),
            (SESSION_HEADER, self.session.clone()),
            (CALL_HEADER, self.call_id.clone()),
        ]
        .into_iter()
        .filter_map(|(name, value)| Some((name, value.as_deref().and_then(text)?)))
        .collect()
    }

    /// The caller a request's headers describe; `read` returns a header's
    /// raw bytes. Unreadable values are left out.
    #[must_use]
    pub fn from_headers<'a>(read: impl Fn(&str) -> Option<&'a [u8]>) -> Self {
        let value = |name| {
            read(name)
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
                .and_then(text)
        };
        Self {
            kind: value(KIND_HEADER).as_deref().and_then(Kind::parse),
            client: value(CLIENT_HEADER),
            client_version: value(CLIENT_VERSION_HEADER),
            session: value(SESSION_HEADER),
            call_id: value(CALL_HEADER),
        }
    }
}

/// A header value: printable ASCII, trimmed, 1 to [`MAX_VALUE`] bytes.
fn text(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()
        && value.len() <= MAX_VALUE
        && value.bytes().all(|byte| (0x20..0x7f).contains(&byte)))
    .then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{Caller, Kind};
    use std::collections::HashMap;

    #[test]
    fn kinds_round_trip_and_unknown_kinds_are_kept() {
        for kind in [
            "mcp",
            "cli",
            "dashboard",
            "raycast",
            "desktop",
            "hook",
            "vim-plugin",
        ] {
            assert_eq!(Kind::parse(kind).unwrap().as_str(), kind);
        }
        assert_eq!(Kind::parse(" Raycast "), Some(Kind::Raycast));
        assert_eq!(Kind::parse("zed"), Some(Kind::Other("zed".into())));
        assert!(Kind::hook_name("mash-file-hook") && Kind::hook_name("mash-recall-hook"));
        assert!(!Kind::hook_name("raycast") && !Kind::hook_name("claude-code"));
        for unreadable in ["", "a b", "x".repeat(33).as_str(), "ünïcode", "semi;colon"] {
            assert_eq!(Kind::parse(unreadable), None, "{unreadable}");
        }
        let json = serde_json::to_string(&Kind::Other("zed".into())).unwrap();
        assert_eq!(json, "\"zed\"");
        assert_eq!(serde_json::from_str::<Kind>("\"mcp\"").unwrap(), Kind::Mcp);
    }

    #[test]
    fn a_caller_crosses_its_headers_and_unreadable_values_are_dropped() {
        let caller = Caller {
            kind: Some(Kind::Mcp),
            client: Some("claude-code".into()),
            client_version: Some("2.1.0".into()),
            session: Some("0b7e2c1a-session".into()),
            call_id: Some("example-call".into()),
        };
        let sent: HashMap<&str, String> = caller.headers().into_iter().collect();
        let read = Caller::from_headers(|name| sent.get(name).map(String::as_bytes));
        assert_eq!(read, caller);

        let odd = Caller {
            client: Some("tab\tinside".into()),
            session: Some("s".repeat(super::MAX_VALUE + 1)),
            ..Caller::default()
        };
        assert_eq!(odd.headers().len(), 0);
        let none = Caller::from_headers(|_| None);
        assert_eq!(none, Caller::default());
        let garbage: &[u8] = b"\xff\xfe";
        assert_eq!(Caller::from_headers(|_| Some(garbage)), Caller::default());
    }
}
