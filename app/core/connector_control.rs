//! Connector lifecycle commands shared by the CLI and dashboard.
use super::Paths;
use crate::{AppError, config, provider::Provider};
use mash_protocol::connectors::control::Controls;
pub use mash_protocol::connectors::control::{ConnectorAction, ConnectorControl};

pub async fn change(
    paths: Paths,
    id: String,
    action: ConnectorAction,
    generation: Option<u32>,
) -> Result<ConnectorControl, AppError> {
    crate::blocking(move || {
        let configuration = config::load(paths.config.as_deref())?;
        let configured = configuration.connectors.contains_key(&id)
            || id.parse::<Provider>().is_ok_and(|provider| {
                provider != Provider::Custom && configuration.providers.contains_key(&provider)
            });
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
        // The committed setting also takes effect on periodic reconciliation.
        if let Err(error) = crate::watch::request::ask(&configuration.path) {
            tracing::warn!(%error, "could not wake the index watcher after changing a connector");
        }
        Ok(control)
    })
    .await
}
