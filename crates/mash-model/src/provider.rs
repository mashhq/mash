use serde::{Deserialize, Serialize};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Deserialize,
    Serialize,
    clap::ValueEnum,
    schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    ClaudeCode,
    Codex,
    Opencode,
    Copilot,
    Cursor,
    Grok,
    Antigravity,
    Custom,
}

/// Enum keys keep configuration and routing exhaustive without duplicating a
/// field for every provider. The serialized keys remain provider names.
pub type ProviderRoots = std::collections::BTreeMap<Provider, Vec<std::path::PathBuf>>;

impl Provider {
    /// The exporter is part of a custom chat's stable, namespaced identity.
    pub fn exporter(self, chat: &str) -> Option<&str> {
        if self != Self::Custom {
            return None;
        }
        let name = chat.strip_prefix("custom:")?.split_once(':')?.0;
        valid_exporter(name).then_some(name)
    }
    pub const ALL: &[Self] = &[
        Self::ClaudeCode,
        Self::Codex,
        Self::Opencode,
        Self::Copilot,
        Self::Cursor,
        Self::Grok,
        Self::Antigravity,
        Self::Custom,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
            Self::Copilot => "copilot",
            Self::Cursor => "cursor",
            Self::Grok => "grok",
            Self::Antigravity => "antigravity",
            Self::Custom => "custom",
        }
    }
}

pub fn valid_exporter(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
}

impl std::fmt::Display for Provider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::str::FromStr for Provider {
    type Err = crate::AppError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "claude-code" => Ok(Self::ClaudeCode),
            "codex" => Ok(Self::Codex),
            "opencode" => Ok(Self::Opencode),
            "copilot" => Ok(Self::Copilot),
            "cursor" => Ok(Self::Cursor),
            "grok" => Ok(Self::Grok),
            "antigravity" => Ok(Self::Antigravity),
            "custom" => Ok(Self::Custom),
            _ => Err(crate::AppError::usage("unsupported provider")),
        }
    }
}

impl rusqlite::types::ToSql for Provider {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        Ok(self.as_str().into())
    }
}

impl rusqlite::types::FromSql for Provider {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        value
            .as_str()?
            .parse()
            .map_err(|_| rusqlite::types::FromSqlError::InvalidType)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_providers_keep_stable_names_and_round_trip() {
        use clap::ValueEnum;
        let expected = [
            (Provider::ClaudeCode, "claude-code"),
            (Provider::Codex, "codex"),
            (Provider::Opencode, "opencode"),
            (Provider::Copilot, "copilot"),
            (Provider::Cursor, "cursor"),
            (Provider::Grok, "grok"),
            (Provider::Antigravity, "antigravity"),
            (Provider::Custom, "custom"),
        ];
        assert_eq!(Provider::ALL, Provider::value_variants());
        assert_eq!(Provider::ALL.len(), expected.len());
        for (provider, name) in expected {
            assert_eq!(provider.as_str(), name);
            assert_eq!(name.parse::<Provider>().unwrap(), provider);
            let json = serde_json::to_string(&provider).unwrap();
            assert_eq!(serde_json::from_str::<Provider>(&json).unwrap(), provider);
        }
    }

    #[test]
    fn retired_providers_are_rejected_at_typed_input_boundaries() {
        for name in [
            "gemini-cli",
            "windsurf",
            "cline",
            "aider",
            "hermes",
            "openclaw",
            "pi",
        ] {
            assert!(name.parse::<Provider>().is_err());
            let json = serde_json::to_string(name).unwrap();
            assert!(serde_json::from_str::<Provider>(&json).is_err());
        }
    }
}
