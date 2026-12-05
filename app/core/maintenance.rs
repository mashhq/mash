//! Explicit model installation and canonical service forgetting.
use super::models::{ForgetResponse, ModelsInstallResponse};
use super::required_shared;
use crate::AppError;
use crate::config::ResolvedConfig;
use crate::semantic::Models;
use crate::shared;
use std::path::Path;

pub(super) async fn forget(
    configuration: &ResolvedConfig,
    id: String,
) -> Result<ForgetResponse, AppError> {
    if id.trim().is_empty() {
        return Err(AppError::usage("history ID cannot be empty"));
    }
    shared::client::forget(
        required_shared(configuration)?,
        &shared::protocol::Forget { id, node_id: None },
    )
    .await
}

pub(super) async fn install_models(
    models: &Path,
    configuration: &ResolvedConfig,
) -> Result<ModelsInstallResponse, AppError> {
    let models = models.to_path_buf();
    let (recommended_action, next) = model_install_guidance(configuration);
    crate::blocking(move || {
        let summary = Models::new(models.clone()).install()?;
        Ok(ModelsInstallResponse {
            installed: true,
            model_directory: models,
            summary,
            recommended_action,
            next,
        })
    })
    .await
}

fn model_install_guidance(configuration: &ResolvedConfig) -> (Option<crate::Action>, &'static str) {
    if !configuration.loaded {
        (
            Some(crate::Action::Init),
            "Run `mash init` to set up your histories and build search data. After indexing, pass `--intent related-discussion` to search by meaning.",
        )
    } else if configuration.views.build.dense_enabled() {
        (
            Some(crate::Action::Index),
            "Run `mash index` to refresh search data. Pass `--intent related-discussion` to search by meaning.",
        )
    } else {
        (
            None,
            "Your configuration builds word search only. Set `representations = \"lexical-and-dense\"` in `[views.build]` before running `mash index`. See https://getmash.io/indexing/#enable-semantic-search",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::model_install_guidance;
    use crate::{Action, config, views::config::Representations};

    #[test]
    fn model_install_guidance_matches_the_configuration() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        std::fs::write(&path, "version = 1\nproviders = {}\n").unwrap();
        let mut configuration = config::load(Some(&path)).unwrap();

        let (action, next) = model_install_guidance(&configuration);
        assert_eq!(action, Some(Action::Index));
        assert!(next.contains("--intent related-discussion"));

        configuration.views.build.representations = Representations::LexicalOnly;
        let (action, next) = model_install_guidance(&configuration);
        assert_eq!(action, None);
        assert!(next.contains("`representations = \"lexical-and-dense\"` in `[views.build]`"));
        assert!(next.contains("#enable-semantic-search"));

        configuration.loaded = false;
        let (action, next) = model_install_guidance(&configuration);
        assert_eq!(action, Some(Action::Init));
        assert!(next.contains("mash init"));
    }
}
