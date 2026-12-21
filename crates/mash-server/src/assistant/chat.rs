//! Authenticated, read-only Mashy chat. The Mash service owns each model
//! turn, lookup, and citation before relaying bounded events to the caller.
use super::Service;
use crate::{ApiError, App, AppError, Identity, usage::Asking};
use axum::response::{
    IntoResponse, Response,
    sse::{KeepAlive, Sse},
};
use axum::{
    Json,
    extract::{Extension, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
};
use futures_util::StreamExt;
use mash_llm::{Call, Completion, Function, Message, Tool};
use mash_protocol::shared::protocol::assistant::{
    ANSWER_DEADLINE, CONVERSATION_HEADER, Dialect, Event, FINISH_HANDOFF, HANDOFF_HEADER, Question,
    Reason, ToolQuestion, caller_tools::CallerTools, validate_conversation_id,
};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::sync::{Semaphore, mpsc};

mod answer;
mod caller_tools;
mod docs;
mod handoff;
mod links;
mod lookups;
mod prompt;
#[cfg(all(test, feature = "test-support"))]
mod tests;
use answer::say;
use links::Links;
use lookups::Reader;

const MAX_LOOKUPS: usize = 8;
const MAX_TURNS: usize = 24;
const MAX_TURN: usize = 8_000;
const MAX_HANDOFF_ARGUMENTS: usize = 16_000;
const MAX_REPLY_TOKENS: u32 = 8_000;
const MAX_PROVIDER_REQUEST: usize = 512 * 1024;
static QUESTIONS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(4)));
const ANSWER_NOW: &str = "You have used all your lookups for this question. Answer now from what you found, and do not ask for more.";
/// What the reader is told when a reply hit its length limit before any text.
const OUT_OF_ROOM: &str =
    "The model ran out of room before it wrote an answer. Try again, or ask something narrower.";
/// What the reader is told when the model still has nothing to say.
const NOTHING_TO_SAY: &str =
    "I couldn’t get to an answer in the lookups I had. Try asking about something narrower.";
const INVALID_LOOKUP: &str =
    "One of those lookups is unavailable. Use only a listed read-only lookup.";

pub(crate) async fn ask(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    asking: Asking,
    headers: HeaderMap,
    input: Result<Json<Question>, JsonRejection>,
) -> Result<Response, ApiError> {
    begin(app, identity, asking, &headers, crate::json(input)?, None)
}

pub(crate) async fn ask_with_tools(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    asking: Asking,
    headers: HeaderMap,
    input: Result<Json<ToolQuestion>, JsonRejection>,
) -> Result<Response, ApiError> {
    let ToolQuestion { question, caller } = crate::json(input)?;
    caller.validate()?;
    begin(app, identity, asking, &headers, question, Some(caller))
}

fn begin(
    app: App,
    identity: Identity,
    asking: Asking,
    headers: &HeaderMap,
    question: Question,
    mut caller: Option<CallerTools>,
) -> Result<Response, ApiError> {
    question.ask.validate()?;
    if question.local.agents.len() > 20 {
        return Err(AppError::usage("too many machine status entries").into());
    }
    let service = app
        .assistant
        .service(&identity.group_id)
        .map_err(|error| ApiError(StatusCode::CONFLICT, error))?;
    if let Some(caller) = &mut caller
        && let Some(name) = &caller.tool_set
    {
        caller.tools = service
            .limits
            .tool_sets
            .get(name)
            .ok_or_else(|| AppError::usage("unknown Mashy tool set for this group"))?
            .clone();
    }
    let session_id = if let Some(id) = headers.get(CONVERSATION_HEADER) {
        let id = id
            .to_str()
            .map_err(|_| AppError::usage("invalid conversation ID"))?;
        validate_conversation_id(id)?;
        (service.config.dialect() == Dialect::Openrouter).then(|| session_id(&identity, id))
    } else {
        None
    };
    let permit = QUESTIONS.clone().try_acquire_owned().map_err(|_| {
        ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            AppError::shared("Mashy is answering other questions; try again in a moment"),
        )
    })?;
    let context = Context {
        app,
        identity,
        asking,
        service,
        session_id,
        handoff: caller.is_some()
            || headers
                .get(HANDOFF_HEADER)
                .is_some_and(|value| value == "1"),
        caller,
    };
    let stream = answer::answer(context, question, permit).map(|event| {
        let event = axum::response::sse::Event::default()
            .json_data(&event)
            .unwrap_or_default();
        Ok::<_, std::convert::Infallible>(event)
    });
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response())
}

struct Context {
    app: App,
    identity: Identity,
    asking: Asking,
    service: Service,
    session_id: Option<String>,
    handoff: bool,
    caller: Option<CallerTools>,
}

impl Context {
    fn model_transport(&self) -> super::model::Transport {
        super::model::Transport {
            app: self.app.clone(),
            identity: self.identity.clone(),
            service: self.service.clone(),
            max_request: MAX_PROVIDER_REQUEST,
            session_id: self.session_id.clone(),
        }
    }
}

fn session_id(identity: &Identity, id: &str) -> String {
    let mut hash = blake3::Hasher::new_derive_key("Mash assistant OpenRouter session routing");
    for value in [&identity.group_id, &identity.node_id, id] {
        hash.update(&(value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }
    hash.finalize().to_hex().to_string()
}

/// Why a conversation ended without an answer.
enum Stop {
    Failed(Reason, String),
}

fn failed(reason: Reason, message: &str) -> Stop {
    Stop::Failed(reason, message.to_owned())
}

async fn converse(
    context: &Context,
    question: Question,
    events: &mpsc::Sender<Event>,
) -> Result<bool, Stop> {
    let Question { ask, local } = question;
    let mut tools = lookups::tools();
    let offered = context
        .caller
        .as_ref()
        .map_or(&[][..], |caller| caller.tools.as_slice());
    if context.handoff {
        tools.push(handoff::tool(offered));
    }
    let mut reader = Reader::new(
        ask.utc_offset.unwrap_or(0),
        context.identity.node_id.clone(),
    );
    if let Some(chat) = &ask.open_chat {
        let node = chat
            .node
            .as_deref()
            .filter(|node| !node.is_empty())
            .unwrap_or(&context.identity.node_id);
        reader.saw_chat(node, &chat.id);
    }
    let mut messages = prompt::messages(&ask, &reader, context.handoff);
    if let Some(caller) = &context.caller {
        caller_tools::add_context(&mut messages, caller);
    }
    let mut lookups = 0;
    let mut refused = false;
    let mut seen_calls = std::collections::BTreeSet::new();
    loop {
        let (mut reply, cut) = complete(context, &messages, &tools, &reader, events).await?;
        if context.handoff
            && !cut
            && let [call] = reply.tool_calls.as_slice()
            && call.function.name == FINISH_HANDOFF
        {
            handoff::send(&call.function.arguments, &reader, offered, events).await?;
            return Ok(refused);
        }
        let exhausted = lookups >= MAX_LOOKUPS;
        if cut || reply.tool_calls.is_empty() || exhausted {
            match &reply.content {
                Some(text) if context.handoff => {
                    let delta = links::mend(text, &reader);
                    say(events, Event::Text { delta }).await;
                }
                None if cut => return Err(failed(Reason::Failed, OUT_OF_ROOM)),
                None => {
                    let delta = NOTHING_TO_SAY.to_owned();
                    say(events, Event::Text { delta }).await;
                }
                Some(_) => {}
            }
            return Ok(cut || refused || !reply.tool_calls.is_empty() || context.handoff);
        }
        // Whatever the model wrote beside its request was a note to itself;
        // this tells the browser to drop it.
        say(events, Event::Searching).await;
        let mut results = Vec::new();
        let mut unknown = false;
        reply.tool_calls.retain(|call| {
            lookups += 1;
            if call.id.is_empty()
                || !lookups::offered(&call.function.name)
                || !seen_calls.insert(call.id.clone())
            {
                unknown = true;
                refused = true;
                return false;
            }
            let over_limit = lookups > MAX_LOOKUPS;
            refused |= over_limit;
            results.push((call.clone(), over_limit));
            true
        });
        if reply.content.is_some() || !reply.tool_calls.is_empty() {
            messages.push(reply);
        }
        for (call, over_limit) in results {
            let result = if over_limit {
                "No more lookups for this question.".to_owned()
            } else {
                lookups::run(context, &mut reader, &local, &call.function).await
            };
            messages.push(Message {
                role: "tool",
                content: Some(result),
                tool_calls: Vec::new(),
                tool_call_id: Some(call.id),
            });
        }
        if unknown {
            messages.push(Message::text("user", INVALID_LOOKUP.to_owned()));
        }
        // Telling the service to forbid lookups makes some models say
        // nothing at all, so the model is told in words instead.
        if lookups >= MAX_LOOKUPS {
            messages.push(Message::text("user", ANSWER_NOW.to_owned()));
        }
    }
}

async fn complete(
    context: &Context,
    messages: &[Message],
    tools: &[Tool],
    reader: &Reader,
    events: &mpsc::Sender<Event>,
) -> Result<(Message, bool), Stop> {
    let unreachable = || failed(Reason::Unreachable, "Couldn’t reach the model.");
    let started = std::time::Instant::now();
    let service = &context.service;
    let input = Completion {
        model: &service.config.model,
        messages,
        tools,
        tool_choice: "auto",
        stream: true,
        max_tokens: MAX_REPLY_TOKENS,
        reasoning: service.config.reasoning(),
    };
    let mut stream = mash_llm::stream_on(
        &service.config.base_url,
        &service.token,
        input,
        context.model_transport(),
    )
    .map_err(|_| unreachable())?;
    let mut text = String::new();
    let mut links = Links::default();
    let model_error = |error: rig_core::error::ProviderError| {
        error
            .provider_response_status()
            .and_then(|status| turned_down(status.as_u16()))
            .unwrap_or_else(unreachable)
    };
    while let Some(item) = stream.next().await {
        let item = item.map_err(model_error)?;
        if let rig_core::streaming::Item::Event(rig_core::streaming::StreamEvent::Text {
            text: delta,
            ..
        }) = item
        {
            let delta = if text.is_empty() {
                delta.trim_start().to_owned()
            } else {
                delta
            };
            if text.len() + delta.len() > 64 * 1024 {
                return Err(failed(Reason::Failed, "The model’s reply was too long."));
            }
            text.push_str(&delta);
            if !context.handoff
                && let delta = links.pass(&delta, reader)
                && !delta.is_empty()
            {
                say(events, Event::Text { delta }).await;
            }
        }
    }
    let response = stream.finish().await.map_err(model_error)?;
    let calls = response
        .tool_calls()
        .take(MAX_LOOKUPS + 1)
        .map(|call| Call {
            id: call.id.to_string(),
            r#type: "function",
            function: Function {
                name: call.function.name.to_string(),
                arguments: call
                    .function
                    .raw_arguments()
                    .chars()
                    .take(if context.handoff && call.function.name == FINISH_HANDOFF {
                        MAX_HANDOFF_ARGUMENTS
                    } else {
                        MAX_TURN
                    })
                    .collect(),
            },
        })
        .collect::<Vec<_>>();
    if !context.handoff
        && let delta = links.rest(reader)
        && !delta.is_empty()
    {
        say(events, Event::Text { delta }).await;
    }
    // Sizes and the service's own words for why it stopped; never the text.
    tracing::info!(
        finish = ?response.finish_reason(),
        text_chars = text.chars().count(),
        lookups = calls.len(),
        prompt_tokens = response.usage.input_tokens,
        completion_tokens = response.usage.output_tokens,
        elapsed_ms = mash_model::progress::milliseconds(started),
        "assistant_model_reply"
    );
    let cut = response.finish_reason() == Some(rig_core::completion::FinishReason::Length);
    Ok((
        Message {
            role: "assistant",
            content: (!text.is_empty()).then_some(text),
            tool_calls: calls,
            tool_call_id: None,
        },
        cut,
    ))
}

/// What a status other than success from the model's service means.
fn turned_down(status: u16) -> Option<Stop> {
    if (200..=299).contains(&status) {
        return None;
    }
    tracing::warn!(status, "assistant_model_refused");
    Some(match status {
        401..=403 => failed(
            Reason::Refused,
            "The model’s service refused the key, or the account is out of credit.",
        ),
        429 => failed(
            Reason::Limited,
            "The model’s service is limiting requests. Try again in a moment.",
        ),
        404 => failed(
            Reason::Failed,
            "The model’s service does not know the configured model or address.",
        ),
        _ => failed(Reason::Failed, "The model’s service reported an error."),
    })
}
