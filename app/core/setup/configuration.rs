//! Rewrite detected history choices while retaining the configured service and settings.
use std::path::{Path, PathBuf};

use super::InitPlan;
use crate::AppError;

/// Write setup choices on a blocking worker, checking the local service there.
pub(super) async fn save(
    path: PathBuf,
    semantic: bool,
    plan: Option<InitPlan>,
    connecting_only: bool,
) -> Result<(crate::provider::ProviderRoots, Option<PathBuf>), AppError> {
    crate::blocking(move || {
        write_configuration(
            &path,
            semantic,
            plan.as_ref(),
            super::local_service(),
            connecting_only,
        )
    })
    .await
}

/// `local` is the service `mash services start` runs on this computer, when it has
/// set one up: a first configuration written without a plan connects to it.
pub(super) fn write_configuration(
    path: &Path,
    semantic: bool,
    plan: Option<&InitPlan>,
    local: Option<crate::config::SharedConfig>,
    connecting_only: bool,
) -> Result<(crate::provider::ProviderRoots, Option<PathBuf>), AppError> {
    let providers = match plan {
        Some(plan) => plan.choices.providers.clone(),
        None => crate::config::init::detect()?,
    };
    if providers.is_empty() && !connecting_only {
        return Err(AppError::configuration(
            "no supported agent history was found in its default location. Save a chat with a supported agent, then run `mash init` again. If your chats are stored elsewhere, choose their folder in interactive setup. See https://ragabond.ai/troubleshooting/#nothing-is-indexed-yet",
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
        // A plan that names no service connects to the one started here.
        let mut choices = plan.choices.clone();
        choices.shared = choices.shared.or(local);
        if connecting_only
            && providers.is_empty()
            && let Some(server) = choices.shared
        {
            crate::config::init::connect(&base, server)?
        } else {
            crate::config::init::configure(&base, &choices)?
        }
    } else if let Some(current) = path
        .exists()
        .then(|| crate::config::load(Some(path)).ok())
        .flatten()
    {
        let base = std::fs::read_to_string(path).map_err(AppError::io)?;
        crate::config::init::configure(
            &base,
            &crate::config::init::Choices {
                providers: providers.clone(),
                since_days: current.since_days,
                shared: current.shared.or(local),
                records: current.records,
            },
        )?
    } else {
        // No configuration, or one this version cannot read, such as one an
        // earlier Mash wrote: start from what is found on this machine. A
        // replaced file is kept beside the new one.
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

/// Add the connection to the service `mash services start` runs here to a
/// configuration that names no service, keeping everything else it says. A
/// configuration from before Mash kept history in a service is like that.
/// Returns where the replaced file was kept, or `None` when the
/// configuration already names a service and was left alone.
pub(super) fn connect_existing(
    path: &Path,
    local: crate::config::SharedConfig,
) -> Result<Option<PathBuf>, AppError> {
    let current = crate::config::load(Some(path))?;
    if current.shared.is_some() {
        return Ok(None);
    }
    let base = std::fs::read_to_string(path).map_err(AppError::io)?;
    let text = crate::config::init::connect(&base, local)?;
    crate::config::init::write(path, &text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{Provider, ProviderRoots};

    #[test]
    fn a_search_only_machine_can_save_a_connection_without_agent_histories() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        let mut server = crate::core::host::default_connection();
        server.api_url = "https://mash.example.net".into();
        let plan = InitPlan {
            choices: crate::config::init::Choices {
                providers: ProviderRoots::default(),
                since_days: None,
                shared: Some(server),
                records: crate::records::capture::Policy::default(),
            },
            previous: None,
        };
        assert!(write_configuration(&path, false, Some(&plan), None, false).is_err());
        write_configuration(&path, false, Some(&plan), None, true).unwrap();
        let saved = crate::config::load(Some(&path)).unwrap();
        assert!(saved.providers.is_empty());
        assert_eq!(saved.shared.unwrap().api_url, "https://mash.example.net");
    }

    #[test]
    fn setup_first_configuration_connects_to_the_service_started_here() {
        let root = tempfile::tempdir().unwrap();
        let history = root.path().join("history");
        std::fs::create_dir(&history).unwrap();
        let providers = ProviderRoots::from([(Provider::Codex, vec![history])]);
        let plain = crate::config::init::render(&providers, false).unwrap();
        let local = crate::core::host::default_connection();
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

    /// Found upgrading a computer from Mash 0.3: its configuration names no
    /// service, `init` kept it as it was, and the first index then failed.
    #[test]
    fn setup_connects_a_kept_configuration_that_names_no_service() {
        let root = tempfile::tempdir().unwrap();
        let history = root.path().join("history");
        std::fs::create_dir(&history).unwrap();
        let path = root.path().join("config.toml");
        // What Mash 0.3.3 wrote, with a setting the reader chose.
        let before = format!(
            "version = 1\n\n[index]\nsince_days = 30\n\n[providers.claude-code]\nroots = [{history:?}]\n\n[views.build]\nrepresentations = \"lexical-only\"\n\n[views.query]\nintent = \"exact-mention\"\n"
        );
        std::fs::write(&path, &before).unwrap();
        let local = crate::core::host::default_connection();
        let previous = connect_existing(&path, local.clone()).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(previous).unwrap(), before);
        let after = crate::config::load(Some(&path)).unwrap();
        assert_eq!(after.shared.unwrap().api_url, local.api_url);
        assert_eq!(after.since_days, Some(30));
        assert_eq!(
            after.providers,
            ProviderRoots::from([(Provider::ClaudeCode, vec![history])])
        );
        // A configuration that names a service is left alone.
        let connected = std::fs::read_to_string(&path).unwrap();
        assert!(connect_existing(&path, local).unwrap().is_none());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), connected);
    }

    /// Found on a machine running the Mash service: a kept configuration
    /// naming no history was refused with "select at least one history
    /// location" when setup connected it, so the dashboard's plugin
    /// reinstall failed there.
    #[test]
    fn setup_connects_a_kept_configuration_that_names_no_history() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        std::fs::write(&path, "version=1\nproviders={}\n").unwrap();
        let local = crate::core::host::default_connection();
        assert!(connect_existing(&path, local.clone()).unwrap().is_some());
        let after = crate::config::load(Some(&path)).unwrap();
        assert_eq!(after.shared.unwrap().api_url, local.api_url);
        assert!(after.providers.is_empty());
    }

    /// Found on a machine that had published to a shared index: Mash 0.4
    /// refused its configuration, and so every command, `init --force`
    /// included.
    #[test]
    fn setup_force_replaces_a_configuration_this_version_cannot_read() {
        let root = tempfile::tempdir().unwrap();
        let history = root.path().join("history");
        std::fs::create_dir(&history).unwrap();
        let path = root.path().join("config.toml");
        let before = format!(
            "version = 1\n\n[index]\ndestination = \"both\"\n\n[providers.codex]\nroots = [{history:?}]\n"
        );
        std::fs::write(&path, &before).unwrap();
        let refused = crate::config::load(Some(&path)).unwrap_err().error.message;
        assert!(refused.contains("unknown field `destination`"), "{refused}");
        assert!(refused.contains("mash init --force"), "{refused}");
        assert!(refused.contains("settings-that-are-no-longer-accepted"));
        // A kept configuration is not rewritten around the error.
        let local = crate::core::host::default_connection();
        assert!(connect_existing(&path, local.clone()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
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
        assert!(write_configuration(&path, false, Some(&plan), None, false).is_err());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# concurrent edit\n"
        );
        assert!(!root.path().join("config.toml.previous").exists());
        std::fs::write(&path, &original).unwrap();
        write_configuration(&path, false, Some(&plan), None, false).unwrap();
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
