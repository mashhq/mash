//! Agent access to the existing Mashy question service.
use super::{Mash, core, tool_result};
use mash_app::shared::protocol::assistant::{
    Ask, OpenChat, Speaker, Turn,
    caller_tools::{CallerTool, CallerToolResult, CallerTools},
};
use mash_model::AppError;
use pulldown_cmark::{Event, Parser, Tag};
use rmcp::{
    RoleServer,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, ProgressNotificationParam},
    service::RequestContext,
    tool, tool_router,
};
use serde::Deserialize;

const OPT_IN: &str = "MASH_MCP_ALLOW_MASHY";

#[derive(Deserialize, rmcp::schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct AskMashy {
    /// The new question about Mash history. The configured model provider receives it.
    question: String,
    /// Recent user and assistant turns before this question, oldest first. Reuse them for follow-ups.
    #[serde(default)]
    messages: Vec<Turn>,
    /// The archived chat and owning machine for questions about a specific chat.
    open_chat: Option<OpenChat>,
    /// An opaque ID reused within one conversation for provider routing. Mash stores no session for it.
    conversation_id: Option<String>,
    /// Return actionable gaps to a calling agent. Send findings back in normal follow-up messages.
    #[serde(default)]
    handoff: bool,
    /// Name of a group tool set registered in the Mash service's configuration.
    /// Use either `tool_set` or inline tools.
    tool_set: Option<String>,
    /// Optional read-only tools the calling agent can run when Mashy requests them.
    #[serde(default)]
    tools: Vec<CallerTool>,
    /// Results of the preceding batch of caller tool requests, identified by ID and name.
    #[serde(default)]
    tool_results: Vec<CallerToolResult>,
    /// Minutes east of UTC for date words such as “yesterday”. Defaults to UTC.
    utc_offset: Option<i32>,
}

#[tool_router(router = assistant_router, vis = "pub(super)")]
impl Mash {
    #[tool(
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = true
        ),
        description = "Ask Mashy to gather and synthesize evidence from retained Mash history. Uses the configured model service and can incur charges. Use only when the person asks for Mashy. Requires MASH_MCP_ALLOW_MASHY=1 on this MCP server. Set handoff=true to get actionable gaps. Select a registered tool_set or supply inline tools you can run for read-only evidence. When outcome.status is needs_tools, review each tool request before running it and send back tool_results on a follow-up. For follow-ups send prior messages, the same chat if relevant, and the same opaque conversation_id."
    )]
    async fn ask_mashy(
        &self,
        Parameters(mut input): Parameters<AskMashy>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        if std::env::var(OPT_IN).as_deref() != Ok("1") {
            return tool_result(Err(AppError::usage(
                "enable agent access by setting MASH_MCP_ALLOW_MASHY=1 in the Mash MCP server’s environment",
            )));
        }
        // The service only consumes the 24 most recent turns including the question.
        if input.messages.len() > 23 {
            return tool_result(Err(AppError::usage("send at most 23 prior turns to Mashy")));
        }
        input.messages.push(Turn {
            role: Speaker::User,
            content: input.question,
        });
        let ask = Ask {
            messages: input.messages,
            open_chat: input.open_chat,
            passage: None,
            utc_offset: input.utc_offset,
        };
        let token = context.meta.get_progress_token();
        let mut steps = 0.0;
        let work = core::assistant::ask(
            &self.paths,
            ask,
            input.conversation_id.as_deref(),
            input.handoff,
            CallerTools {
                tool_set: input.tool_set,
                tools: input.tools,
                tool_results: input.tool_results,
            },
            || {
                steps += 1.0;
                let notification = token.clone().map(|token| {
                    ProgressNotificationParam::new(token, steps)
                        .with_message("Mashy is reading history")
                });
                let peer = context.peer.clone();
                async move {
                    if let Some(notification) = notification {
                        let _ = tokio::time::timeout(
                            std::time::Duration::from_secs(2),
                            peer.notify_progress(notification),
                        )
                        .await;
                    }
                }
            },
        );
        let answer = tokio::select! {
            biased;
            () = context.ct.cancelled() => return tool_result(Err(AppError::shared("the Mashy question was cancelled"))),
            answer = work => match answer {
                Ok(answer) => answer,
                Err(error) => return tool_result(Err(error)),
            },
        };
        result(&answer)
    }
}

pub(super) fn result(answer: &core::assistant::Answer) -> CallToolResult {
    let citations = citations(&answer.answer);
    let mut result = serde_json::json!({"answer": answer.answer, "citations": citations, "outcome": answer.outcome});
    if let Some(handoff) = &answer.handoff {
        result["handoff"] = serde_json::json!(handoff);
    }
    if !answer.tool_requests.is_empty() {
        result["tool_requests"] = serde_json::json!(answer.tool_requests);
    }
    let (mut output, text) = match &answer.outcome {
        core::assistant::Outcome::Failed { message, .. } => {
            (CallToolResult::structured_error(result), message)
        }
        _ => (CallToolResult::structured(result), &answer.answer),
    };
    output.content = vec![ContentBlock::text(text)];
    output
}

fn citations(answer: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    Parser::new(answer)
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. })
                if dest_url.split_once(':').is_some_and(|(scheme, target)| {
                    !target.is_empty() && matches!(scheme, "chat" | "memory" | "docs")
                }) =>
            {
                let uri = dest_url.into_string();
                seen.insert(uri.clone()).then_some(uri)
            }
            _ => None,
        })
        .collect()
}
