//! `projects` arguments: the group's projects, or one of the person's
//! decisions about them.
use crate::{Mash, Operation};
use mash_app::projects::{Change, Colour, Identifier, List};
use mash_app::records::{Kind, Scope, moving};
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
    Move,
}

#[derive(Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Projects {
    /// list (the default) reads; every other action is the person's decision.
    #[serde(default)]
    pub(crate) action: Action,
    /// join, describe: the project, by its repository address in any
    /// spelling, or by a folder for a project without a repository.
    pub(crate) project: Option<Identifier>,
    /// join, detach: a repository address in any spelling, or a machine and
    /// an absolute folder.
    pub(crate) identifier: Option<Identifier>,
    /// describe: the name; without it the project is called after its
    /// repository.
    pub(crate) name: Option<String>,
    /// describe: a palette colour; without it the colour is cleared.
    pub(crate) colour: Option<Colour>,
    /// describe: a topic icon's name; without it the icon is cleared.
    pub(crate) icon: Option<mash_model::topic_icon::TopicIcon>,
    /// move: these records, by ID, saved on any machine.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) records: Vec<String>,
    /// move: records saved under this scope or anything of its project.
    pub(crate) from: Option<Scope>,
    /// move: only records of this kind.
    pub(crate) kind: Option<Kind>,
    /// move: only records saved at or after this time (Unix ms).
    pub(crate) after: Option<i64>,
    /// move: and before this time.
    pub(crate) before: Option<i64>,
    /// move: the scope the records move to.
    pub(crate) to: Option<Scope>,
    /// move: the revision of the preview being confirmed. Without it the
    /// answer is the preview and nothing moves.
    pub(crate) confirm: Option<String>,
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
            Action::Move => {
                return Ok(Operation::RecordMove(moving::Request {
                    ids: self.records,
                    from: self.from,
                    kind: self.kind,
                    after: self.after,
                    before: self.before,
                    to: required(self.to, "to", "move")?,
                    confirm: self.confirm,
                }));
            }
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
        description = "List the group's projects, link an address or folder to one, or move records to another scope; change something only when the person asks. A project is a repository, keyed by its address in one spelling (github.com/owner/name), or a folder on one machine when there is no repository; records saved under a scope belong to its project on every machine. Link (join) says two things are the same: an alias makes an earlier address of the repository, a fork, a folder, or a folder that moved part of a project, and nothing is rewritten. Mash adds an alias by itself only for a rename: the same folder seen under a new address that kept the repository's name or owner. list shows each project's aliases, detected or confirmed, and cases: folders whose chats ran under addresses that are not one project. detach removes an alias (an address Mash had joined then stands alone and is not joined again). describe sets the project's name, colour and icon. move says records belong somewhere else: name them by records (IDs) or by from (a scope, with optional kind, after, before) and give to; the first call is a preview that counts and lists what would move and returns a revision, and nothing moves until the same call is repeated with confirm set to that revision, after the person agreed to the preview. A moved record gains a revision that keeps the scope it moved from, so moving it back undoes it; its statement, saved time, review state, evidence and confirmations are unchanged. Records of every machine move to an address or to personal; a folder or a chat is this machine's, so only its records move there and elsewhere counts the others."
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
            r#"{"action":"join","identifier":{"kind":"folder","node_id":"laptop","path":"/src/notes"},"project":{"kind":"repository","address":"sam/atlas"}}"#,
        )
        .unwrap();
        let Ok(Operation::ProjectChange(Change::Join { project, .. })) = join.operation() else {
            panic!("a join");
        };
        assert_eq!(
            project,
            Identifier::Repository {
                address: "sam/atlas".into()
            }
        );
        let missing: Projects = serde_json::from_str(
            r#"{"action":"join","project":{"kind":"repository","address":"sam/atlas"}}"#,
        )
        .unwrap();
        let error = missing.operation().unwrap_err();
        assert_eq!(error.error.message, "projects action join needs identifier");
        let describe: Projects = serde_json::from_str(
            r#"{"action":"describe","project":{"kind":"repository","address":"sam/atlas"},"name":"Atlas","colour":"chart-2"}"#,
        )
        .unwrap();
        assert!(matches!(
            describe.operation(),
            Ok(Operation::ProjectChange(Change::Describe {
                icon: None,
                ..
            }))
        ));
        // A move without a confirm is a read: its preview.
        let preview: Projects = serde_json::from_str(
            r#"{"action":"move","from":{"kind":"local_project","path":"/src/notes"},"kind":"decision","to":{"kind":"personal"}}"#,
        )
        .unwrap();
        let Ok(operation @ Operation::RecordMove(_)) = preview.operation() else {
            panic!("a move");
        };
        assert!(!operation.writes());
        let confirmed: Projects = serde_json::from_str(
            r#"{"action":"move","records":["record/a/1"],"to":{"kind":"personal"},"confirm":"abc"}"#,
        )
        .unwrap();
        assert!(confirmed.operation().unwrap().writes());
        let nowhere: Projects =
            serde_json::from_str(r#"{"action":"move","records":["r"]}"#).unwrap();
        assert_eq!(
            nowhere.operation().unwrap_err().error.message,
            "projects action move needs to"
        );
        assert!(serde_json::from_str::<Projects>(r#"{"action":"merge"}"#).is_err());
    }
}
