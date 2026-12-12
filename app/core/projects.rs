//! Projects through the configured service: where this process is, the
//! group's projects, and the person's decisions about them.
use super::{Operation, Response, required_shared};
use crate::config::{ResolvedConfig, SharedConfig};
use crate::projects::{Key, Observed, Place};
use crate::shared::client::projects as client;
use crate::{AppError, records::Scope};
use mash_model::platform::checkout::{self, Checkout};
use std::path::Path;

/// The place a checkout is, as the service is told.
pub(super) fn place(checkout: &Checkout) -> Place {
    Place {
        folder: checkout.toplevel.clone(),
        main_folder: checkout.main.clone(),
        origin: checkout.origin.clone(),
    }
}

/// Tell the service which checkout `directory` is in, so an address or a
/// worktree it has not seen resolves to its project. A service that does not
/// answer is no reason to fail what follows.
pub(super) async fn observe(shared: &SharedConfig, checkout: &Checkout) -> Option<Observed> {
    match client::observe(shared, &place(checkout)).await {
        Ok(observed) => Some(observed),
        Err(error) => {
            tracing::debug!(error = %error.error.message, "the service did not take this checkout");
            None
        }
    }
}

/// Before a recall: when the scope names the checkout this process runs in,
/// tell the service about it first. An agent in a renamed repository then
/// recalls what was saved under its earlier address.
pub(super) async fn observe_scope(shared: &SharedConfig, scope: &Scope, directory: &Path) {
    if !matches!(scope, Scope::Repository { .. } | Scope::LocalProject { .. }) {
        return;
    }
    let Some(found) = checkout::of(directory).await else {
        return;
    };
    let here = match scope {
        Scope::Repository { identity } => {
            let named = Key::repository(identity);
            named.is_some() && named == found.origin.as_deref().and_then(Key::repository)
        }
        Scope::LocalProject { path } => {
            let named = Key::folder("here", path);
            named.is_some()
                && [Some(found.toplevel.as_str()), found.main.as_deref()]
                    .into_iter()
                    .flatten()
                    .any(|folder| Key::folder("here", folder) == named)
        }
        Scope::Personal | Scope::Chat { .. } => false,
    };
    if here {
        observe(shared, &found).await;
    }
}

pub(super) async fn run(
    operation: Operation,
    configuration: &ResolvedConfig,
) -> Result<Response, AppError> {
    let shared = required_shared(configuration)?;
    let output = configuration.redaction.output();
    match operation {
        Operation::Projects(request) => {
            let mut listing = client::list(shared, &request).await?;
            for project in &mut listing.projects {
                project.key = output.text(&project.key);
                for alias in &mut project.aliases {
                    match &mut alias.identifier {
                        crate::projects::Identifier::Repository { address } => {
                            *address = output.text(address);
                        }
                        crate::projects::Identifier::Folder { path, .. } => {
                            *path = output.text(path);
                        }
                    }
                }
            }
            for case in &mut listing.cases {
                case.folder = output.text(&case.folder);
            }
            Ok(Response::Projects(listing))
        }
        Operation::ProjectChange(change) => client::change(shared, &change)
            .await
            .map(Response::ProjectChanged),
        Operation::RecordMove(request) => {
            let mut moved = crate::shared::client::records::relocate(shared, &request).await?;
            moved.to.redact(output);
            for record in &mut moved.records {
                record.scope.redact(output);
            }
            Ok(Response::RecordMoved(moved))
        }
        _ => Err(AppError::internal("invalid project operation")),
    }
}
