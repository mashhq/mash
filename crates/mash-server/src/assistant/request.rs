//! A chat-completions request as the gateway accepts it: exactly the
//! top-level fields Mash's model client (Rig's `OpenAI` and `OpenRouter`
//! chat wires) sends, each typed, and no other. Message content, tool
//! parameters and a reply schema are the provider's own JSON and pass
//! through as they are; what the gateway rules on is typed: the model, the
//! roles, every lookup offered or called, the reply allowance and the
//! reasoning, which the service's configuration sets: a client's
//! `reasoning_effort` or `OpenRouter` `reasoning` is replaced by what the
//! configuration names, in the field the upstream takes, or removed; a
//! client may only turn it off.
use mash_model::AppError;
use mash_protocol::shared::protocol::assistant::{Dialect, offered};
use mash_protocol::shared::server::configuration::Assistant;
use mash_search::config::{Reasoning, ReasoningEffort};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Messages one request may carry.
pub(super) const MAX_MESSAGES: usize = 200;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Completion {
    pub(super) model: String,
    messages: Vec<Message>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<Tool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_choice: Option<ToolChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    temperature: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_completion_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    response_format: Option<ResponseFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stream: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<ReasoningEffort>,
    /// `OpenRouter`'s reasoning: an effort or a budget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning: Option<ReasoningParameter>,
    /// `OpenRouter`'s routing: only that a provider must take every
    /// parameter sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider: Option<Provider>,
    /// Assigned by the service from the authenticated conversation header.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub(super) session_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Message {
    role: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    content: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<ToolCall>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    /// A reasoning model's thinking, sent back as its dialect spells it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning_content: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reasoning_details: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Function {
    Function,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ToolCall {
    id: String,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    kind: Option<Function>,
    function: Called,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Called {
    name: String,
    arguments: Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Tool {
    #[serde(rename = "type")]
    kind: Function,
    function: Definition,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parameters: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    strict: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Auto,
    None,
    Required,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(untagged)]
enum ToolChoice {
    Mode(Mode),
    Named(Named),
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Named {
    #[serde(rename = "type")]
    kind: Function,
    function: Name,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Name {
    name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Format {
    Text,
    JsonObject,
    JsonSchema,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ResponseFormat {
    #[serde(rename = "type")]
    kind: Format,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    json_schema: Option<Value>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StreamOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    include_usage: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReasoningParameter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<ReasoningEffort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Provider {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    require_parameters: Option<bool>,
}

impl Completion {
    /// The request in `body`, when it is one the gateway forwards for
    /// `config`, with the service's reasoning set; else what is wrong.
    pub(super) fn checked(body: &[u8], config: &Assistant) -> Result<Self, AppError> {
        let mut completion: Self = serde_json::from_slice(body).map_err(|error| {
            AppError::usage(format!(
                "the assistant takes a chat-completions request with only the fields Mash sends: {error}"
            ))
        })?;
        if !config.serves(&completion.model) {
            return Err(AppError::usage(
                "the request names a model the service's [assistant] does not configure",
            ));
        }
        if completion.messages.is_empty() || completion.messages.len() > MAX_MESSAGES {
            return Err(AppError::usage(format!(
                "a request carries 1 to {MAX_MESSAGES} messages"
            )));
        }
        completion.lookups_offered()?;
        let cap = config.reply_cap();
        match (completion.max_tokens, completion.max_completion_tokens) {
            (Some(tokens), None) | (None, Some(tokens)) if (1..=cap).contains(&tokens) => {}
            (Some(_), None) | (None, Some(_)) => {
                return Err(AppError::usage(format!(
                    "a request may ask for 1 to {cap} reply tokens"
                )));
            }
            _ => {
                return Err(AppError::usage(
                    "a request names its reply allowance once, as max_tokens or max_completion_tokens",
                ));
            }
        }
        // A client may turn reasoning off, which only lowers what a request
        // spends (a question's extract and answer do); it never raises it.
        // Off is sent where the upstream reads it: to OpenRouter always,
        // elsewhere only when the configuration names reasoning, since a
        // model configured without it may refuse the field.
        let off = completion.reasoning_effort == Some(ReasoningEffort::None)
            || completion
                .reasoning
                .as_ref()
                .is_some_and(|asked| asked.effort == Some(ReasoningEffort::None));
        completion.reasoning_effort = None;
        completion.reasoning = None;
        let openrouter = config.dialect() == Dialect::Openrouter;
        let configured = config.reasoning();
        let reasoning = if off && (openrouter || configured != Reasoning::default()) {
            Reasoning {
                effort: Some(ReasoningEffort::None),
                max_tokens: None,
            }
        } else {
            configured
        };
        for (field, value) in reasoning.fields(openrouter) {
            let unencoded = || AppError::internal("encode the configured reasoning");
            match field.as_str() {
                "reasoning" => {
                    completion.reasoning =
                        Some(serde_json::from_value(value).map_err(|_| unencoded())?);
                }
                "reasoning_effort" => {
                    completion.reasoning_effort =
                        Some(serde_json::from_value(value).map_err(|_| unencoded())?);
                }
                _ => return Err(unencoded()),
            }
        }
        Ok(completion)
    }

    /// Every lookup the request offers, forces or carries a call to is one
    /// of Mash's read-only lookups.
    fn lookups_offered(&self) -> Result<(), AppError> {
        let offers = self.tools.iter().flatten().map(|tool| &tool.function.name);
        let forced = match &self.tool_choice {
            Some(ToolChoice::Named(named)) => Some(&named.function.name),
            _ => None,
        };
        let called = self
            .messages
            .iter()
            .flat_map(|message| message.tool_calls.iter().flatten())
            .map(|call| &call.function.name);
        match offers
            .chain(forced)
            .chain(called)
            .find(|name| !offered(name))
        {
            Some(name) => Err(AppError::usage(format!(
                "the assistant offers only Mash's read-only lookups; {name:?} is not one"
            ))),
            None => Ok(()),
        }
    }

    /// The reply tokens the request asks for.
    pub(super) fn reply_tokens(&self) -> u32 {
        self.max_tokens
            .or(self.max_completion_tokens)
            .unwrap_or_default()
    }

    pub(super) fn streams(&self) -> bool {
        self.stream == Some(true)
    }
}
