//! The chat-completions format, as far as Mashy uses it: its questions, and
//! the reflections it writes.

#[derive(Clone, serde::Serialize)]
pub struct Message {
    pub role: &'static str,
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<Call>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl Message {
    pub fn text(role: &'static str, content: String) -> Self {
        Self {
            role,
            content: Some(content),
            tool_calls: Vec::new(),
            tool_call_id: None,
        }
    }
}

#[derive(Clone, Default, serde::Serialize)]
pub struct Call {
    pub id: String,
    pub r#type: &'static str,
    pub function: Function,
}

#[derive(Clone, Default, serde::Serialize)]
pub struct Function {
    pub name: String,
    /// The arguments as the model wrote them: a JSON object in a string.
    pub arguments: String,
}

#[derive(serde::Serialize)]
pub struct Tool {
    pub r#type: &'static str,
    pub function: Definition,
}

#[derive(serde::Serialize)]
pub struct Definition {
    pub name: String,
    pub description: String,
    /// The tool's own JSON Schema, passed through as it is.
    pub parameters: serde_json::Value,
}

#[derive(Clone, Copy, serde::Serialize)]
pub struct Completion<'a> {
    pub model: &'a str,
    pub messages: &'a [Message],
    pub tools: &'a [Tool],
    pub tool_choice: &'static str,
    pub stream: bool,
    pub max_tokens: u32,
    /// Sent in the fields its service takes (`Reasoning::fields`).
    #[serde(skip)]
    pub reasoning: crate::config::Reasoning,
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
            reasoning: crate::config::Reasoning::default(),
        };
        let value = serde_json::to_value(request).unwrap();
        assert!(value.get("reasoning_effort").is_none() && value.get("reasoning").is_none());
    }
}
