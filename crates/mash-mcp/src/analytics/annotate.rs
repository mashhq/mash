//! `annotate`: the service's annotation of chats, for an agent. Reading what
//! a run would cost, following a run and reading a chat's notes only read;
//! starting a run sends chats' dialogue to the model service the Mash
//! service is set up with and spends the person's money, so it needs the
//! token of an estimate the agent showed the person, and the person's yes.
//! The same typed core the dashboard relays through does the work.
use crate::{Mash, Operation};
use mash_app::core::annotations::Request;
use mash_app::shared::protocol::annotations::{Cancel, ChatRequest, Requester, Selection, Start};
use mash_model::AppError;
use rmcp::schemars;
use rmcp::{handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    /// What annotating the selection would send and cost; sends nothing.
    #[default]
    Estimate,
    /// Start annotating the selection against an estimate's token.
    Start,
    /// The group's run in progress, else its latest, and whether the
    /// service annotates for this group at all.
    Status,
    /// Stop a run after the chat it is sending.
    Cancel,
    /// One chat's notes, and the notes of its chapters.
    Chat,
    /// Background annotation: whether it runs, the chats it is sending and
    /// has left, its spend today and this month against its limits, and
    /// what the person left out. Only reads; the person decides about it in
    /// the dashboard.
    Background,
    /// The group's topics, grouped from the chats' topic phrases, broadest
    /// first, and its subjects, merged from the spellings of choices'
    /// subjects, with how each stands; those of a selection's chats when
    /// given.
    Topics,
}

#[derive(Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Annotate {
    /// estimate (the default), status, chat, background and topics only read;
    /// start and cancel act.
    #[serde(default)]
    pub(crate) action: Action,
    /// estimate, start, topics: which chats, by `scope` (a period, projects,
    /// agents, machines and topics, as `query_analytics` takes them) with
    /// `nodes`, or by `chats`, each with its `node_id`.
    pub(crate) selection: Option<Selection>,
    /// start: the `token` of the estimate the person agreed to.
    pub(crate) token: Option<String>,
    /// cancel: the run's ID from status.
    pub(crate) run: Option<String>,
    /// chat: the chat's ID.
    pub(crate) chat_id: Option<String>,
    /// chat: the machine that holds it; this machine when left out.
    pub(crate) node_id: Option<String>,
}

fn required<T>(value: Option<T>, field: &str, action: &str) -> Result<T, AppError> {
    value.ok_or_else(|| AppError::usage(format!("annotate action {action} needs {field}")))
}

impl Annotate {
    /// The request these arguments ask for.
    pub(crate) fn request(self) -> Result<Request, AppError> {
        Ok(match self.action {
            Action::Estimate => {
                Request::Estimate(required(self.selection, "selection", "estimate")?)
            }
            Action::Start => Request::Start(Start {
                selection: required(self.selection, "selection", "start")?,
                token: required(
                    self.token,
                    "token (from an estimate the person agreed to)",
                    "start",
                )?,
                requested_by: Requester::Agent,
            }),
            Action::Status => Request::Status,
            Action::Cancel => Request::Cancel(Cancel {
                id: required(self.run, "run", "cancel")?,
            }),
            Action::Chat => Request::Chat(ChatRequest {
                node_id: self.node_id.unwrap_or_default(),
                chat_id: required(self.chat_id, "chat_id", "chat")?,
            }),
            Action::Background => Request::Background,
            Action::Topics => Request::Topics(match self.selection {
                Some(selection) if selection.chats.is_some() => {
                    return Err(AppError::usage(
                        "annotate action topics takes a scope, not named chats",
                    ));
                }
                Some(selection) => mash_app::shared::protocol::topics::Request {
                    nodes: selection.nodes,
                    scope: selection.scope,
                },
                None => mash_app::shared::protocol::topics::Request::default(),
            }),
        })
    }
}

impl Mash {
    /// The tools that act on the person's behalf beyond records: projects
    /// and annotation.
    pub(crate) fn acting_routers() -> rmcp::handler::server::router::tool::ToolRouter<Self> {
        Self::projects_router() + Self::annotate_router()
    }
}

#[tool_router(router = annotate_router, vis = "pub(crate)")]
impl Mash {
    #[tool(
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = true
        ),
        description = "Annotate chats with the model service the Mash service is set up with: a note per chapter, then a goal, an outcome, friction moments, choices and topic phrases per chat, each citing a message. Before starting anything, read what is already annotated with SQL over annotations and annotation_facts (query_analytics; latest rows whose state is current). estimate (the default) says what annotating a selection would send and cost (chats, the model service's host, tokens, approximate dollars, what is skipped) and returns a token; it sends nothing. start sends the selected chats' dialogue to that service and spends the person's money: call it only when the person asked for annotation and agreed to that estimate, with the estimate's token and the same selection; a changed selection is refused. A run stops admitting chats once it would spend more than that estimate plus the group's margin (20% unless configured): its status then says over_estimate, what it wrote is kept, and a new estimate covers the rest, for the person to agree to again. One run at a time; status follows it (enabled false means the service does not annotate for this group) and cancel stops it after the current chat. chat reads one chat's notes, including the person's corrections, and the notes of its chapters (a few summary sentences, friction and choices per chapter, each citing a message); claims name the chapter items they rest on in sources. background reads the service's background annotation, which the person may have opted into: its state (off, unapproved, paused with who paused it and why, limited until resumes_at, working, waiting), the chats it is sending, how many quiet chats are left (ready) and how many wait to go quiet (active), tokens and approximate dollars spent today and this month against its limits, and the projects, agents and chats left out. Approving, pausing, resuming and exclusions are the person's, in the dashboard's settings. Each run also groups the chats' topic phrases into named topics in levels (its estimate's topics part says what that adds); topics lists them, broadest first, with how many phrases still wait to be placed. Read them with SQL too: topics, chat_topics (a chat's topics at every level) and topic_phrases, and filter any query's scope by topics. Runs also merge the spellings of choices' subjects (pg, Postgres, PostgreSQL 19) into subjects with canonical names: topics lists them too, and SQL reads subjects, chat_subjects and subject_mentions."
    )]
    async fn annotate(&self, Parameters(input): Parameters<Annotate>) -> CallToolResult {
        match input.request() {
            Ok(request) => self.perform(Operation::Annotations(request)).await,
            Err(error) => crate::tool_result(Err(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimate_is_the_default_and_a_start_needs_its_token() {
        let estimate: Annotate =
            serde_json::from_str(r#"{"selection":{"chats":[{"node_id":"laptop","chat_id":"c"}]}}"#)
                .unwrap();
        let request = estimate.request().unwrap();
        assert!(matches!(request, Request::Estimate(_)));
        assert!(!request.writes());
        let unconfirmed: Annotate = serde_json::from_str(
            r#"{"action":"start","selection":{"chats":[{"node_id":"laptop","chat_id":"c"}]}}"#,
        )
        .unwrap();
        let error = unconfirmed.request().unwrap_err();
        assert!(
            error.error.message.contains("token"),
            "{}",
            error.error.message
        );
        let start: Annotate = serde_json::from_str(
            r#"{"action":"start","token":"t","selection":{"chats":[{"node_id":"laptop","chat_id":"c"}]}}"#,
        )
        .unwrap();
        let Ok(Request::Start(start)) = start.request() else {
            panic!("a start");
        };
        assert_eq!(start.requested_by, Requester::Agent);
        assert!(Request::Start(start).writes());
        let status: Annotate = serde_json::from_str(r#"{"action":"status"}"#).unwrap();
        assert!(!status.request().unwrap().writes());
        let chat: Annotate = serde_json::from_str(r#"{"action":"chat","chat_id":"c"}"#).unwrap();
        assert!(matches!(chat.request(), Ok(Request::Chat(_))));
        let background: Annotate = serde_json::from_str(r#"{"action":"background"}"#).unwrap();
        let background = background.request().unwrap();
        assert!(matches!(background, Request::Background));
        assert!(!background.writes());
        let topics: Annotate = serde_json::from_str(r#"{"action":"topics"}"#).unwrap();
        let request = topics.request().unwrap();
        assert!(matches!(request, Request::Topics(_)));
        assert!(!request.writes());
        assert!(serde_json::from_str::<Annotate>(r#"{"action":"start","key":"k"}"#).is_err());
    }
}
