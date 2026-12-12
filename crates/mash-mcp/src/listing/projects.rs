//! `projects` arguments: the group's projects, or one of the person's
//! decisions about them.
use crate::{Mash, Operation};
use mash_app::projects::{Change, Colour, Identifier, List};
use mash_model::AppError;
use rmcp::schemars;
use rmcp::{handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    /// The projects, what each is known by, and folders worth a look.
    #[default]
    List,
    Join,
    Detach,
    Describe,
}

#[derive(Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Projects {
    /// list (the default) reads; every other action is the person's decision.
    #[serde(default)]
    pub(crate) action: Action,
    /// join, describe: the project's repository address, in any spelling.
    pub(crate) project: Option<String>,
    /// join, detach: a repository address in any spelling, or a machine and
    /// an absolute folder.
    pub(crate) identifier: Option<Identifier>,
    /// describe: the name; without it the project is called after its
    /// repository.
    pub(crate) name: Option<String>,
    /// describe: a palette colour; without it the colour is cleared.
    pub(crate) colour: Option<Colour>,
    /// describe: a topic icon's name; without it the icon is cleared.
    pub(crate) icon: Option<String>,
}

fn required<T>(value: Option<T>, field: &str, action: &str) -> Result<T, AppError> {
    value.ok_or_else(|| AppError::usage(format!("projects action {action} needs {field}")))
}

impl Projects {
    /// The read or the decision these arguments ask for.
    pub(crate) fn operation(self) -> Result<Operation, AppError> {
        let change = match self.action {
            Action::List => return Ok(Operation::Projects(List::default())),
            Action::Join => Change::Join {
                identifier: required(self.identifier, "identifier", "join")?,
                project: required(self.project, "project", "join")?,
            },
            Action::Detach => Change::Detach {
                identifier: required(self.identifier, "identifier", "detach")?,
            },
            Action::Describe => Change::Describe {
                project: required(self.project, "project", "describe")?,
                name: self.name,
                colour: self.colour,
                icon: self.icon,
            },
        };
        Ok(Operation::ProjectChange(change))
    }
}

#[tool_router(router = projects_router, vis = "pub(crate)")]
impl Mash {
    #[tool(
        annotations(read_only_hint = false, destructive_hint = false),
        description = "List the group's projects, or apply one of the person's decisions about them. A project is a repository, keyed by its address in one spelling (github.com/owner/name); records saved under a repository scope belong to it on every machine. An alias makes something else part of a project: an earlier address of the repository, a fork, or a folder on one machine. Mash adds an alias by itself only for a rename: the same folder seen under a new address that kept the repository's name or owner. list shows each project's aliases with detected or confirmed, and cases: folders whose chats ran under addresses that are not one project. Change something only when the person asks: join makes identifier part of project, detach removes that (an address Mash had joined then stands alone and is not joined again), describe sets the project's name, colour and icon. Records keep the scope they were saved under; joining changes what recall_records and list_records return for the project. Repeating a change is safe."
    )]
    async fn projects(&self, Parameters(input): Parameters<Projects>) -> CallToolResult {
        match input.operation() {
            Ok(operation) => self.perform(operation).await,
            Err(error) => crate::tool_result(Err(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_is_the_default_and_a_decision_names_what_it_needs() {
        let list: Projects = serde_json::from_str("{}").unwrap();
        assert!(matches!(list.operation(), Ok(Operation::Projects(_))));
        let join: Projects = serde_json::from_str(
            r#"{"action":"join","identifier":{"kind":"folder","node_id":"laptop","path":"/src/notes"},"project":"sam/atlas"}"#,
        )
        .unwrap();
        let Ok(Operation::ProjectChange(Change::Join { project, .. })) = join.operation() else {
            panic!("a join");
        };
        assert_eq!(project, "sam/atlas");
        let missing: Projects =
            serde_json::from_str(r#"{"action":"join","project":"sam/atlas"}"#).unwrap();
        let error = missing.operation().unwrap_err();
        assert_eq!(error.error.message, "projects action join needs identifier");
        let describe: Projects = serde_json::from_str(
            r#"{"action":"describe","project":"sam/atlas","name":"Atlas","colour":"chart-2"}"#,
        )
        .unwrap();
        assert!(matches!(
            describe.operation(),
            Ok(Operation::ProjectChange(Change::Describe {
                icon: None,
                ..
            }))
        ));
        assert!(serde_json::from_str::<Projects>(r#"{"action":"merge"}"#).is_err());
    }
}
