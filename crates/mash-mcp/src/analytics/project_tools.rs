use crate::{Mash, Operation, core::history_evidence};
use history_evidence::project_tools::{Comparison, Failures, FollowThrough, Project, Request};
use rmcp::{handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router};

#[tool_router(router = project_router, vis = "pub(in crate::analytics)")]
impl Mash {
    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Get a cited catch-up on one project across its chats: work by topic, saved decisions, recorded outcomes and failures, explicit handoffs, and annotation coverage. Supply the project key, folder or exact display name. Defaults to the last 14 days. Uses no model."
    )]
    async fn project_brief(&self, Parameters(input): Parameters<Project>) -> CallToolResult {
        self.project_report(Request::Brief(input)).await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Follow a specific decision within a project. Gives saved rationale, recorded supersessions, later dialogue and related file, commit, issue and PR observations. Uses an exact text phrase for subject and defaults to the last 90 days. A mention does not establish a merge or release. Uses no model."
    )]
    async fn decision_follow_through(
        &self,
        Parameters(input): Parameters<FollowThrough>,
    ) -> CallToolResult {
        self.project_report(Request::FollowThrough(input)).await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Group observed failures by recorded tool, program, status and exit code. Returns counts, affected chats, a representative citation and a later recorded success for the same tool and program where found in the sample chat. Missing outcomes do not establish success. Defaults to the last 30 days. Uses no model."
    )]
    async fn recurring_failures(&self, Parameters(input): Parameters<Failures>) -> CallToolResult {
        self.project_report(Request::Failures(input)).await
    }

    #[tool(
        annotations(read_only_hint = true, destructive_hint = false),
        description = "Compare retained work across two explicit periods. Returns chats, messages, session activity and measured time, recorded failures, coverage and representative chats. Give nonoverlapping baseline and current periods. Optionally select a project and machines. Uses no model."
    )]
    async fn compare_periods(&self, Parameters(input): Parameters<Comparison>) -> CallToolResult {
        self.project_report(Request::Comparison(input)).await
    }

    async fn project_report(&self, request: Request) -> CallToolResult {
        self.execute(Operation::HistoryEvidence(
            history_evidence::Request::Project(request),
        ))
        .await
    }
}
