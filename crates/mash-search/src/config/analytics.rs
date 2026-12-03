//! The separately installed Mash Insights runtime. Queries never install it.
use std::path::{Component, PathBuf};

use serde::{Deserialize, Serialize};

use crate::AppError;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Analytics {
    /// An executable on PATH or an absolute path, invoked without a shell.
    pub executable: PathBuf,
}

impl Default for Analytics {
    fn default() -> Self {
        Self {
            executable: PathBuf::from("mash-insights"),
        }
    }
}

impl Analytics {
    pub(super) fn validate(&self) -> Result<(), AppError> {
        let text = self.executable.to_string_lossy();
        let mut components = self.executable.components();
        let name_only =
            matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none();
        if text.is_empty()
            || text.chars().any(char::is_control)
            || (!self.executable.is_absolute() && !name_only)
        {
            return Err(AppError::configuration(
                "analytics executable must be a name on PATH or an absolute path",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::document::parse_document;

    #[test]
    fn analytics_configuration_defaults_to_installed_executable() {
        let parsed = parse_document(b"version = 1\n[providers]\n").unwrap();
        assert_eq!(parsed.analytics, Analytics::default());
        assert_eq!(parsed.analytics.executable, PathBuf::from("mash-insights"));
    }

    #[test]
    fn analytics_configuration_is_strict_and_does_not_resolve_executable() {
        let config = "version = 1\n[providers]\n[analytics]\nexecutable = 'custom-mash-insights'\n";
        assert_eq!(
            parse_document(config.as_bytes())
                .unwrap()
                .analytics
                .executable,
            PathBuf::from("custom-mash-insights")
        );
        for field in [
            "executable = ''",
            "executable = './mash-insights'",
            "executable = '../mash-insights'",
            "executable = '.'",
            "executable = \"bad\\nname\"",
            "command = 'python -m mash_insights'",
            "executable = 'mash-insights'\narguments = ['--unsafe']",
        ] {
            let config = format!("version = 1\n[providers]\n[analytics]\n{field}\n");
            assert!(parse_document(config.as_bytes()).is_err(), "{field}");
        }
        let path = std::env::temp_dir().join("uninstalled-mash-insights");
        assert!(Analytics { executable: path }.validate().is_ok());
    }
}
