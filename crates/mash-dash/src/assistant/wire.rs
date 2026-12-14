//! The chat-completions format, as far as Mashy uses it: its questions, and
//! the reflections it writes.

#[derive(Clone, serde::Serialize)]
pub(crate) struct Message {
    pub(crate) role: &'static str,
    pub(crate) content: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) tool_calls: Vec<Call>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) tool_call_id: Option<String>,
}

impl Message {
    pub(crate) fn text(role: &'static str, content: String) -> Self {
        Self {
            role,
            content: Some(content),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }
}

#[derive(Clone, Default, serde::Serialize)]
pub(crate) struct Call {
    pub(crate) id: String,
    pub(crate) r#type: &'static str,
    pub(crate) function: Function,
}

#[derive(Clone, Default, serde::Serialize)]
pub(crate) struct Function {
    pub(crate) name: String,
    /// The arguments as the model wrote them: a JSON object in a string.
    pub(crate) arguments: String,
}

#[derive(serde::Serialize)]
pub(crate) struct Tool {
    pub(crate) r#type: &'static str,
    pub(crate) function: Definition,
}

#[derive(serde::Serialize)]
pub(crate) struct Definition {
    pub(crate) name: String,
    pub(crate) description: String,
    /// The tool's own JSON Schema, passed through as it is.
    pub(crate) parameters: serde_json::Value,
}

#[derive(serde::Serialize)]
pub(crate) struct Completion<'a> {
    pub(crate) model: &'a str,
    pub(crate) messages: &'a [Message],
    pub(crate) tools: &'a [Tool],
    pub(crate) tool_choice: &'static str,
    pub(crate) stream: bool,
    pub(crate) max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reasoning_effort: Option<crate::config::ReasoningEffort>,
}

#[cfg(test)]
mod tests {
    #[test]
    fn unspecified_reasoning_is_not_sent_to_the_service() {
        let request = super::Completion {
            model: "fixture/model",
            messages: &[],
            tools: &[],
            tool_choice: "auto",
            stream: false,
            max_tokens: 24_000,
            reasoning_effort: None,
        };
        let value = serde_json::to_value(request).unwrap();
        assert!(value.get("reasoning_effort").is_none());
    }
}
