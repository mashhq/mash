//! Connector lifecycle commands shared by the CLI and dashboard.
use super::Paths;
use crate::{AppError, config, provider::Provider};
pub use mash_protocol::connectors::control::{ConnectorAction, ConnectorControl};
pub use mash_protocol::connectors::registry::Installed;
pub use mash_protocol::connectors::registry::staged::StagedConnectors;
use mash_protocol::connectors::{control::Controls, registry};
use std::path::PathBuf;

pub(super) fn load_packages(configuration: &mut config::ResolvedConfig) -> Result<(), AppError> {
    configuration.connectors = registry::merge(
        &configuration.path.with_file_name("ingestion"),
        std::mem::take(&mut configuration.connectors),
    )?;
    Ok(())
}

pub async fn change(
    paths: Paths,
    id: String,
    action: ConnectorAction,
    generation: Option<u32>,
) -> Result<ConnectorControl, AppError> {
    crate::blocking(move || {
        let mut configuration = config::load(paths.config.as_deref())?;
        load_packages(&mut configuration)?;
        let configured = match id.parse::<Provider>() {
            Ok(provider) => {
                provider != Provider::Custom && configuration.providers.contains_key(&provider)
            }
            Err(_) => configuration.connectors.contains_key(&id),
        };
        if !configured {
            return Err(AppError::configuration(
                "connector has no configured source folders",
            ));
        }
        let control = Controls::change(
            &configuration.path.with_file_name("ingestion"),
            &id,
            action,
            generation,
        )?;
        wake(&configuration.path);
        Ok(control)
    })
    .await
}

pub async fn install(
    paths: Paths,
    package: PathBuf,
    key: PathBuf,
    roots: Vec<PathBuf>,
) -> Result<Installed, AppError> {
    crate::blocking(move || {
        let configuration = config::load(paths.config.as_deref())?;
        let installed = registry::install(
            &configuration.path.with_file_name("ingestion"),
            &package,
            &key,
            roots,
        )?;
        wake(&configuration.path);
        Ok(installed)
    })
    .await
}

pub async fn update(paths: Paths, id: String, package: PathBuf) -> Result<Installed, AppError> {
    crate::blocking(move || {
        let configuration = config::load(paths.config.as_deref())?;
        let installed = registry::update(
            &configuration.path.with_file_name("ingestion"),
            &id,
            &package,
        )?;
        wake(&configuration.path);
        Ok(installed)
    })
    .await
}

pub async fn staged_packages(paths: Paths) -> Result<StagedConnectors, AppError> {
    crate::blocking(move || {
        let configuration = config::load(paths.config.as_deref())?;
        registry::staged::list(
            &configuration.path.with_file_name("ingestion"),
            &configuration.path.with_file_name("connector-inbox"),
            &configuration.providers,
        )
    })
    .await
}

pub async fn activate_staged(
    paths: Paths,
    id: String,
    review: String,
) -> Result<Installed, AppError> {
    crate::blocking(move || {
        let configuration = config::load(paths.config.as_deref())?;
        let installed = registry::staged::apply(
            &configuration.path.with_file_name("ingestion"),
            &configuration.path.with_file_name("connector-inbox"),
            &configuration.providers,
            &id,
            &review,
        )?;
        wake(&configuration.path);
        Ok(installed)
    })
    .await
}

fn wake(configuration: &std::path::Path) {
    if let Err(error) = crate::watch::request::ask(configuration) {
        tracing::warn!(%error, "could not wake the index watcher after changing a connector");
    }
}
