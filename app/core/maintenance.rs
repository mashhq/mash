//! Explicit model installation and canonical service forgetting.
use super::insights::forget::Forgot;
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
    let result = shared::client::forget(
        required_shared(configuration)?,
        &shared::protocol::Forget { id, node_id: None },
    )
    .await?;
    // The server removes its own runtime's reflection copies; a local runtime
    // keeps its copies here. The forget has committed either way, and a copy
    // left behind is still deleted when its period is next read.
    if result.forgotten {
        forget_reflections(configuration, Forgot::Chat(&result.id)).await;
    }
    forget_usage(configuration, result.id.clone(), false).await;
    Ok(result)
}

/// Apply a memory change; forgetting one also removes it from this
/// machine's usage log.
pub(super) async fn mutate_record(
    configuration: &ResolvedConfig,
    request: &crate::records::Mutation,
) -> Result<crate::records::Receipt, AppError> {
    if request.change.has_session_citations() {
        super::indexing::run(configuration, super::IndexRequest::default()).await?;
    }
    let receipt =
        shared::client::records::mutate(super::required_shared(configuration)?, request).await?;
    if matches!(request.change, crate::records::Change::Forget { .. }) {
        // As for a chat: the months written with the record, and every kept
        // copy of a month's facts, which may show its statement.
        forget_reflections(configuration, Forgot::Record(&receipt.record_id)).await;
        forget_usage(configuration, receipt.record_id.clone(), true).await;
    }
    Ok(receipt)
}

async fn forget_reflections(configuration: &ResolvedConfig, forgot: Forgot<'_>) {
    if let Err(error) = super::insights::forget::local(configuration, forgot).await {
        tracing::warn!(
            error = %error.error.message,
            "the local Insights runtime did not remove its reflection copies"
        );
    }
}

/// Delete the calls in this machine's usage log that name the forgotten chat
/// or memory, and keep the `forget` call's own row from naming it. The
/// forget has committed on the service either way, so a failure here is
/// logged, not returned.
async fn forget_usage(configuration: &ResolvedConfig, id: String, record: bool) {
    if let Some(trace) = crate::usage::Trace::current() {
        let noted = id.clone();
        trace.note(|details| details.forgotten = Some(noted));
    }
    let path = configuration.path.clone();
    let deleted = crate::blocking(move || {
        let forgotten = if record {
            crate::usage::Forgotten::Record(&id)
        } else {
            crate::usage::Forgotten::Chat(&id)
        };
        crate::usage::forget(&path, forgotten)
    })
    .await;
    if let Err(error) = deleted {
        tracing::warn!(
            error = %error.error.message,
            "the usage log kept calls that name what was forgotten"
        );
    }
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
    if configuration.loaded {
        (
            None,
            "Query models are installed on this machine. Semantic search also requires models and `representations = \"lexical-and-dense\"` in `[views.build]` on your Mash service. Once the service is ready, pass `--intent related-discussion` to search by meaning. See https://getmash.io/indexing/#enable-semantic-search",
        )
    } else {
        (
            Some(crate::Action::Init),
            "Run `mash init` to set up your histories and build search data. After indexing, pass `--intent related-discussion` to search by meaning.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::model_install_guidance;
    use crate::{Action, config, views::config::Representations};

    #[test]
    fn model_install_guidance_uses_service_owned_representations() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("config.toml");
        std::fs::write(&path, "version = 1\nproviders = {}\n").unwrap();
        let mut configuration = config::load(Some(&path)).unwrap();

        let (action, next) = model_install_guidance(&configuration);
        assert_eq!(action, None);
        assert!(next.contains("--intent related-discussion"));
        assert!(next.contains("on your Mash service"));

        configuration.views.build.representations = Representations::LexicalOnly;
        let (action, next) = model_install_guidance(&configuration);
        assert_eq!(action, None);
        assert_eq!(
            next,
            model_install_guidance(&config::load(Some(&path)).unwrap()).1
        );
        assert!(next.contains("#enable-semantic-search"));

        configuration.loaded = false;
        let (action, next) = model_install_guidance(&configuration);
        assert_eq!(action, Some(Action::Init));
        assert!(next.contains("mash init"));
    }
}
