//! Dashboard authorization and typed relay for service-owned writing receipts.
use crate::{AppError, Dash, config};
use mash_app::core::insights::{document_sections::WritingStatus, report_writing::Action};

pub(in crate::insights) type Status = WritingStatus;

pub(super) async fn send(
    state: &Dash,
    starting: bool,
    action: impl FnOnce(bool) -> Action,
) -> Result<Status, AppError> {
    let path = state.paths.config.clone();
    let config = tokio::task::spawn_blocking(move || config::load(path.as_deref()))
        .await
        .map_err(|_| AppError::internal("load report writing configuration"))??;
    if starting
        && config
            .assistant
            .as_ref()
            .is_some_and(|assistant| !assistant.enabled)
    {
        return Err(AppError::configuration(
            "Enable Mashy on this machine to write a reflection.",
        ));
    }
    let service = config.shared.as_ref().ok_or_else(|| {
        AppError::configuration("Configure the Mash service before writing a report.")
    })?;
    mash_app::shared::client::report_writing::run(service, &action(config.decisions.is_some()))
        .await
}
