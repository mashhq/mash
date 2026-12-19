//! Private, revisioned connector controls shared by the indexer and its clients.
use crate::AppError;
use mash_model::{platform::durable, provider::valid_exporter};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

const FILE: &str = "connector-controls.toml";
const LIMIT: usize = 128 * 1024;
const MAX_CONTROLS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectorControl {
    pub enabled: bool,
    pub generation: u32,
}

impl Default for ConnectorControl {
    fn default() -> Self {
        Self {
            enabled: true,
            generation: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorAction {
    Enable,
    Disable,
    Restart,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Controls {
    connectors: BTreeMap<String, ConnectorControl>,
}

impl Controls {
    pub fn load(directory: &Path) -> Result<Self, AppError> {
        let bytes = match durable::read(&directory.join(FILE), LIMIT) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(AppError::io(error)),
        };
        let text = std::str::from_utf8(&bytes).map_err(|_| invalid())?;
        let controls: Self = toml::from_str(text).map_err(|_| invalid())?;
        if controls.connectors.len() > MAX_CONTROLS
            || controls.connectors.keys().any(|id| !valid_exporter(id))
        {
            return Err(invalid());
        }
        Ok(controls)
    }

    pub fn get(&self, id: &str) -> ConnectorControl {
        self.connectors.get(id).copied().unwrap_or_default()
    }

    pub fn change(
        directory: &Path,
        id: &str,
        action: ConnectorAction,
        expected: Option<u32>,
    ) -> Result<ConnectorControl, AppError> {
        if !valid_exporter(id) {
            return Err(AppError::configuration("invalid connector ID"));
        }
        durable::directory(directory).map_err(AppError::io)?;
        let _lock = durable::lock(&directory.join("connector-controls.lock"))
            .map_err(AppError::io)?
            .ok_or_else(|| AppError::conflict("another process is changing connector controls"))?;
        let mut controls = Self::load(directory)?;
        let current = controls.get(id);
        if expected.is_some_and(|generation| generation != current.generation) {
            return Err(AppError::conflict(
                "the connector changed; refresh its state and try again",
            ));
        }
        let enabled = match action {
            ConnectorAction::Enable => true,
            ConnectorAction::Disable => false,
            ConnectorAction::Restart if current.enabled => true,
            ConnectorAction::Restart => {
                return Err(AppError::configuration(
                    "enable the connector before restarting it",
                ));
            }
        };
        if enabled == current.enabled && !matches!(action, ConnectorAction::Restart) {
            return Ok(current);
        }
        if controls.connectors.len() >= MAX_CONTROLS && !controls.connectors.contains_key(id) {
            return Err(AppError::configuration("too many connector controls"));
        }
        let next = ConnectorControl {
            enabled,
            generation: current
                .generation
                .checked_add(1)
                .ok_or_else(|| AppError::configuration("connector generation limit reached"))?,
        };
        controls.connectors.insert(id.to_owned(), next);
        let text = toml::to_string(&controls).map_err(|_| invalid())?;
        if text.len() > LIMIT {
            return Err(invalid());
        }
        durable::replace(&directory.join(FILE), text.as_bytes()).map_err(AppError::io)?;
        Ok(next)
    }
}

fn invalid() -> AppError {
    AppError::configuration("invalid local connector controls")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connector_controls_are_independent_and_stale_changes_are_refused() {
        let queue = tempfile::tempdir().unwrap();
        let path = queue.path();
        let disabled = Controls::change(path, "codex", ConnectorAction::Disable, Some(0)).unwrap();
        assert_eq!(
            disabled,
            ConnectorControl {
                enabled: false,
                generation: 1
            }
        );
        assert!(Controls::change(path, "codex", ConnectorAction::Enable, Some(0)).is_err());
        assert!(Controls::change(path, "codex", ConnectorAction::Restart, Some(1)).is_err());
        let enabled = Controls::change(path, "codex", ConnectorAction::Enable, Some(1)).unwrap();
        let restarted = Controls::change(path, "codex", ConnectorAction::Restart, Some(2)).unwrap();
        assert!(enabled.enabled && restarted.enabled);
        assert_eq!(restarted.generation, enabled.generation + 1);
        assert_eq!(
            Controls::load(path).unwrap().get("cursor"),
            ConnectorControl::default()
        );
    }
}
