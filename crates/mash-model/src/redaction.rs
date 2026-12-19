mod detection;
mod json;
pub use detection::{private, projection, text};
use serde::{Deserialize, Serialize};

/// Where a node masks recognizable credentials, configured under `[redaction]`.
/// Each destination defaults on; credentials in canonical history are never
/// masked (`<private>` spans never reach it: see [`private_text`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[schemars(rename = "RedactionSettings")]
pub struct Settings {
    /// CLI and MCP output: search, view, chat listing and attachments.
    pub output: bool,
    /// History uploaded to the shared server. Changing it republishes everything.
    pub publication: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            output: true,
            publication: true,
        }
    }
}

/// Masking for one destination; a disabled policy passes text through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    enabled: bool,
}

/// Masking is the default wherever a destination is not configured.
impl Default for Policy {
    fn default() -> Self {
        Self::ON
    }
}

/// A digest of the masking rules themselves: this module's source. A stored
/// value masked under rules with the same digest is masked again the same
/// way, so a writer may keep it instead of masking it again.
pub fn rules() -> &'static str {
    static RULES: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    RULES.get_or_init(|| {
        let mut hasher = blake3::Hasher::new();
        for source in [
            include_str!("redaction.rs"),
            include_str!("redaction/detection.rs"),
            include_str!("redaction/json.rs"),
        ] {
            hasher.update(&(source.len() as u64).to_le_bytes());
            hasher.update(source.as_bytes());
        }
        hasher.finalize().to_hex().to_string()
    })
}

impl Policy {
    pub const ON: Self = Self { enabled: true };

    pub const fn new(enabled: bool) -> Self {
        Self { enabled }
    }

    pub const fn enabled(self) -> bool {
        self.enabled
    }

    pub fn text(self, value: &str) -> String {
        if self.enabled {
            text(value)
        } else {
            value.to_owned()
        }
    }

    pub fn projection(self, value: &str) -> String {
        if self.enabled {
            projection(value)
        } else {
            value.to_owned()
        }
    }

    /// Mask display text and its offset-preserving search projection.
    /// A shared input needs only one credential scan.
    pub fn text_and_projection(self, content: &str, dialogue: &str) -> (String, String) {
        if self.enabled && content == dialogue {
            detection::text_and_projection(content)
        } else {
            (self.text(content), self.projection(dialogue))
        }
    }

    pub fn attachments(self, value: &mut [crate::attachments::Metadata]) {
        if self.enabled {
            attachments(value);
        }
    }

    pub fn tools(self, value: &mut crate::tools::Activity) {
        if self.enabled {
            value.redact();
        }
    }
}

impl Settings {
    pub const fn output(self) -> Policy {
        Policy::new(self.output)
    }

    pub const fn publication(self) -> Policy {
        Policy::new(self.publication)
    }
}

/// Masks `<private>` spans before canonical history stores a value, so no index, view,
/// export or publication derived from canonical history holds them.
pub fn private_text(value: &mut String) {
    if let std::borrow::Cow::Owned(masked) = private(value) {
        *value = masked;
    }
}

/// Whether the credential detector behind masking finds anything in `text`.
pub fn credentials(value: &str) -> bool {
    text(value) != value
}

/// Chat-template markers that would let stored text pose as another turn or a
/// system prompt when an agent reads it back. A short fixed list, matched
/// without regard to ASCII case.
const CONTROL_TOKENS: &[&str] = &[
    "<|im_start|>",
    "<|im_end|>",
    "<|endoftext|>",
    "[INST]",
    "[/INST]",
    "</s>",
    "<system>",
    "</system>",
];

/// Transcript speaker labels, which count only at the start of a line.
const CONTROL_SPEAKERS: &[&str] = &["Human:", "Assistant:"];

/// The first model-control token `text` contains, if any.
pub fn control_token(text: &str) -> Option<&'static str> {
    let folded = text.to_ascii_lowercase();
    CONTROL_TOKENS
        .iter()
        .copied()
        .find(|token| folded.contains(&token.to_ascii_lowercase()))
        .or_else(|| {
            text.lines().find_map(|line| {
                let line = line.trim_start_matches([' ', '\t', '\r']);
                CONTROL_SPEAKERS
                    .iter()
                    .copied()
                    .find(|speaker| line.starts_with(speaker))
            })
        })
}

pub fn attachments(records: &mut [crate::attachments::Metadata]) {
    for record in records {
        record.name = text(&record.name);
        record.media_type = text(&record.media_type);
    }
}

#[cfg(test)]
mod tests;
