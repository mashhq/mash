//! The group's projects, and the one route through which the dashboard
//! changes them: joining an address or folder to a project, detaching one,
//! naming and styling a project, and moving memories between projects.
//!
//! Reading the projects changes nothing. A change is a typed decision about
//! the projects as the page showed them, never a command or a path the
//! service did not already know by name. Like a review it is a POST held to
//! the request's own origin, behind sign-in, and accepted on the machine
//! itself or from a dashboard started with a services configuration. The
//! request states the revision of the projects the page read: a page that is
//! out of date is refused with a conflict, and nothing is tried again. A move
//! is always previewed first; its confirm names the preview, and the service
//! refuses one whose selection changed. Both reach the service under the
//! dashboard's machine credential.
use std::sync::Arc;

use aide::axum::ApiRouter;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mash_model::AppError;

use super::{Dash, Operation, Request, core, json_result};
use crate::projects::{Change, Changed, Listing};
use crate::records::moving;

const PROJECTS: &str = "/api/projects";
const CHANGE: &str = "/api/projects/change";

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use super::contract::{changes, reads};
    use aide::axum::routing::{get_with, post_with};
    router
        .api_route(
            PROJECTS,
            get_with(
                read,
                reads::<Projects>(
                    PROJECTS,
                    "The group's projects with what else each is known by.",
                ),
            ),
        )
        .api_route(
            CHANGE,
            post_with(
                change,
                changes::<Edited>(
                    CHANGE,
                    "Join, detach, describe a project or move memories, against the projects the page read.",
                ),
            ),
        )
}

/// The projects, the revision a change names, and whether this dashboard
/// takes one.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "DashboardProjects")]
struct Projects {
    #[serde(flatten)]
    listing: Listing,
    /// Names the projects' names, styles and aliases as read; counts and
    /// folders worth a look are left out, so indexing does not change it.
    revision: String,
    editable: bool,
}

/// What the browser sends: one change or one move, and the revision of the
/// projects the page showed.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ProjectEdit")]
struct Edit {
    revision: String,
    #[serde(default)]
    change: Option<Change>,
    /// A move: a preview without `confirm`, then the confirm naming it.
    #[serde(default, rename = "move")]
    relocate: Option<moving::Request>,
}

#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ProjectEdited")]
struct Edited {
    #[serde(skip_serializing_if = "Option::is_none")]
    changed: Option<Changed>,
    #[serde(skip_serializing_if = "Option::is_none")]
    moved: Option<moving::Response>,
}

fn editable(state: &Dash) -> bool {
    state.loopback || state.services.managed()
}

async fn execute(state: &Dash, operation: Operation) -> Result<core::Response, AppError> {
    core::execute(Request {
        paths: state.paths.clone(),
        operation,
    })
    .await
}

async fn listing(state: &Dash) -> Result<Listing, AppError> {
    match execute(state, Operation::Projects(crate::projects::List {})).await? {
        core::Response::Projects(listing) => Ok(listing),
        _ => Err(AppError::internal("read the projects")),
    }
}

/// What a change depends on: each project's key, name, style and aliases.
pub(crate) fn revision(listing: &Listing) -> String {
    let mut decided: Vec<_> = listing
        .projects
        .iter()
        .map(|project| {
            let aliases: Vec<_> = project
                .aliases
                .iter()
                .map(|alias| (&alias.identifier, alias.source))
                .collect();
            (
                &project.key,
                &project.name,
                project.colour,
                project.icon,
                aliases,
            )
        })
        .collect();
    decided.sort_by(|a, b| a.0.cmp(b.0));
    let bytes = serde_json::to_vec(&decided).unwrap_or_default();
    blake3::hash(&bytes).to_hex()[..32].to_owned()
}

async fn read(State(state): State<Arc<Dash>>) -> Response {
    match listing(&state).await {
        Ok(listing) => axum::Json(Projects {
            revision: revision(&listing),
            listing,
            editable: editable(&state),
        })
        .into_response(),
        Err(error) => json_result(Err(error)),
    }
}

fn refusal(status: StatusCode, error: &AppError) -> Response {
    (
        status,
        axum::Json(serde_json::json!({ "error": error.error })),
    )
        .into_response()
}

async fn change(
    State(state): State<Arc<Dash>>,
    input: Result<axum::Json<Edit>, JsonRejection>,
) -> Response {
    if !editable(&state) {
        return refusal(
            StatusCode::FORBIDDEN,
            &AppError::configuration(
                "projects can be changed on the machine itself, or from a dashboard started with a services configuration",
            ),
        );
    }
    let operation = match input {
        Ok(axum::Json(Edit {
            revision,
            change: Some(change),
            relocate: None,
        })) => (revision, Operation::ProjectChange(change)),
        Ok(axum::Json(Edit {
            revision,
            change: None,
            relocate: Some(request),
        })) => (revision, Operation::RecordMove(request)),
        _ => {
            return refusal(
                StatusCode::BAD_REQUEST,
                &AppError::usage("invalid project change: send one change or one move"),
            );
        }
    };
    let (stated, operation) = operation;
    // A preview reads; everything else is held to the projects as read.
    let previews =
        matches!(&operation, Operation::RecordMove(request) if request.confirm.is_none());
    if !previews {
        match listing(&state).await {
            Ok(listing) if revision(&listing) == stated => {}
            Ok(_) => {
                return refusal(
                    StatusCode::CONFLICT,
                    &crate::records::conflict(
                        "the projects changed since this page read them; nothing was changed",
                    ),
                );
            }
            Err(error) => return json_result(Err(error)),
        }
    }
    match execute(&state, operation).await {
        Ok(core::Response::ProjectChanged(changed)) => axum::Json(Edited {
            changed: Some(changed),
            moved: None,
        })
        .into_response(),
        Ok(core::Response::RecordMoved(moved)) => axum::Json(Edited {
            changed: None,
            moved: Some(moved),
        })
        .into_response(),
        Ok(_) => json_result(Err(AppError::internal("change a project"))),
        Err(error) if error.error.kind == crate::ErrorKind::Conflict => {
            refusal(StatusCode::CONFLICT, &error)
        }
        Err(error) => json_result(Err(error)),
    }
}
