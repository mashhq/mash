//! Rewrite detected history choices while retaining the configured service and settings.
use std::path::{Path, PathBuf};

use super::InitPlan;
use crate::AppError;

/// `local` is the service `mash services start` runs on this computer, when it has
/// set one up: a first configuration written without a plan connects to it.
pub(super) fn write_configuration(
    path: &Path,
    semantic: bool,
    plan: Option<&InitPlan>,
    local: Option<crate::config::SharedConfig>,
) -> Result<(crate::provider::ProviderRoots, Option<PathBuf>), AppError> {
    let providers = match plan {
        Some(plan) => plan.choices.providers.clone(),
        None => crate::config::init::detect()?,
    };
    if providers.is_empty() {
        return Err(AppError::configuration(
            "no supported agent history was found in its default location. Save a chat with a supported agent, then run `mash init` again. If your chats are stored elsewhere, choose their folder in interactive setup. See https://getmash.io/troubleshooting/#nothing-is-indexed-yet",
        ));
    }
    let text = if let Some(plan) = plan {
        let current = match std::fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(AppError::io(error)),
        };
        if current != plan.previous {
            return Err(AppError::configuration(
                "configuration changed during setup; run `mash init` again",
            ));
        }
        let base = match &plan.previous {
            Some(text) => text.clone(),
            None => crate::config::init::render(&providers, semantic)?,
        };
        crate::config::init::configure(&base, &plan.choices)?
    } else if path.exists() {
        let current = crate::config::load(Some(path))?;
        let base = std::fs::read_to_string(path).map_err(AppError::io)?;
        crate::config::init::configure(
            &base,
            &crate::config::init::Choices {
                providers: providers.clone(),
                since_days: current.since_days,
                shared: current.shared,
                records: current.records,
            },
        )?
    } else {
        let text = crate::config::init::render(&providers, semantic)?;
        match local {
            // The rest stays as a first configuration has it: every chat,
            // and memory capture at its default.
            Some(shared) => crate::config::init::configure(
                &text,
                &crate::config::init::Choices {
                    providers: providers.clone(),
                    since_days: None,
                    shared: Some(shared),
                    records: crate::records::capture::Policy::default(),
                },
            )?,
            None => text,
        }
    };
    let previous = crate::config::init::write(path, &text)?;
    Ok((providers, previous))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{Provider, ProviderRoots};

    #[test]
    fn setup_first_configuration_connects_to_the_service_started_here() {
        let root = tempfile::tempdir().unwrap();
        let history = root.path().join("history");
        std::fs::create_dir(&history).unwrap();
        let providers = ProviderRoots::from([(Provider::Codex, vec![history])]);
        let plain = crate::config::init::render(&providers, false).unwrap();
        let local = crate::core::stack::default_connection();
        let connected = crate::config::init::configure(
            &plain,
            &crate::config::init::Choices {
                providers,
                since_days: None,
                shared: Some(local),
                records: crate::records::capture::Policy::default(),
            },
        )
        .unwrap();
        let path = root.path().join("config.toml");
        std::fs::write(&path, &connected).unwrap();
        let server = crate::config::load(Some(&path)).unwrap().shared.unwrap();
        assert_eq!(server.api_url, "http://127.0.0.1:8787");
        assert_eq!(
            (server.group_id.as_str(), server.node_id.as_str()),
            ("personal", "desktop")
        );
        assert_eq!(server.token_env, "MASH_NODE_TOKEN");
        // Without a local service the first configuration names no server.
        std::fs::write(&path, &plain).unwrap();
        assert!(crate::config::load(Some(&path)).unwrap().shared.is_none());
    }

    #[test]
    fn setup_wizard_refuses_changed_config_and_preserves_backup() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        let providers = ProviderRoots::from([(Provider::Codex, vec![root.path().to_owned()])]);
        let original = crate::config::init::render(&providers, false).unwrap();
        std::fs::write(&path, &original).unwrap();
        let plan = InitPlan {
            choices: crate::config::init::Choices {
                records: crate::records::capture::Policy::default(),
                providers,
                since_days: Some(14),
                shared: None,
            },
            previous: Some(original.clone()),
        };
        std::fs::write(&path, "# concurrent edit\n").unwrap();
        assert!(write_configuration(&path, false, Some(&plan), None).is_err());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# concurrent edit\n"
        );
        assert!(!root.path().join("config.toml.previous").exists());
        std::fs::write(&path, &original).unwrap();
        write_configuration(&path, false, Some(&plan), None).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.path().join("config.toml.previous")).unwrap(),
            original
        );
        assert_eq!(
            crate::config::load(Some(&path)).unwrap().since_days,
            Some(14)
        );
    }
}
