//! Finishing answers: back ends' answers on their way to the client, the
//! front's own refusals, and the queue held while a back end is replaced.
use super::super::back_end::Sent;
use super::super::message::{INTERNAL_ERROR, Kind, Message};
use super::super::{MASH_CALL, mash_call_tool};
use super::Session;
use crate::AppError;
use mash_model::ErrorKind;
use serde_json::{Value, json};

impl Session {
    /// A back end answered one of the client's requests.
    pub(super) async fn answered(
        &mut self,
        id: Option<u64>,
        mut answer: Message,
    ) -> Result<(), AppError> {
        let Some(back_end) = self.back_end.as_mut() else {
            return Ok(());
        };
        let Some(pending) = id.and_then(|id| back_end.pending.remove(&id)) else {
            return Ok(());
        };
        answer.id = Some(pending.client_id);
        if let Some(result) = answer.result.as_mut() {
            match pending.sent {
                Sent::ToolsList => add_mash_call(result),
                Sent::ToolCall => {
                    if let Some(failure) = &self.failure {
                        note(result, &failure.reason);
                    }
                }
                Sent::Other => {}
            }
        }
        self.write(&answer).await?;
        self.resume().await
    }

    /// The back end exited: every call it had fails, and the next request
    /// starts another.
    pub(super) async fn closed(&mut self, detail: &str) -> Result<(), AppError> {
        let Some(back_end) = self.back_end.take() else {
            return Ok(());
        };
        let error = unavailable(format!(
            "The Mash back end stopped while this call was running ({detail}). The call may not have finished; the next call starts Mash again."
        ));
        for pending in back_end.pending.into_values() {
            self.answer_error(pending.client_id, pending.sent == Sent::ToolCall, &error)
                .await?;
        }
        self.resume().await
    }

    /// Once the calls a replaced back end was running have finished, sends
    /// on the requests held meanwhile, in order.
    pub(super) async fn resume(&mut self) -> Result<(), AppError> {
        let idle = self
            .back_end
            .as_ref()
            .is_none_or(|back_end| back_end.pending.is_empty());
        if !self.draining || !idle || self.closing {
            return Ok(());
        }
        self.draining = false;
        let held = std::mem::take(&mut self.held);
        for message in held {
            if self.draining {
                self.held.push_back(message);
            } else {
                Box::pin(self.admit(message)).await?;
            }
        }
        Ok(())
    }

    /// Answers a request the front could not send on.
    pub(super) async fn refuse(&mut self, message: &Message, reason: &str) -> Result<(), AppError> {
        let Some(id) = message.id.clone() else {
            return Ok(());
        };
        let tool = message.method.as_deref() == Some("tools/call");
        self.answer_error(id, tool, &unavailable(reason)).await
    }

    /// Answers with Mash's typed error: a failed tool result for a tool
    /// call, as Mash's tools report errors, else a JSON-RPC error.
    pub(super) async fn answer_error(
        &mut self,
        id: Value,
        tool: bool,
        error: &AppError,
    ) -> Result<(), AppError> {
        let typed = serde_json::to_value(error).unwrap_or(Value::Null);
        let answer = if tool {
            Message::answer(
                id,
                json!({
                    "content": [{"type": "text", "text": error.error.message}],
                    "structuredContent": typed,
                    "isError": true,
                }),
            )
        } else {
            Message::failure(id, INTERNAL_ERROR, &error.error.message, Some(typed))
        };
        self.write(&answer).await
    }

    /// The client cancelled a request: one still held is dropped, and one a
    /// back end is running is cancelled by the identifier it was sent with.
    pub(super) async fn cancel(&mut self, mut message: Message) -> Result<(), AppError> {
        let Some(cancelled) = message
            .params
            .as_ref()
            .and_then(|params| params.get("requestId"))
            .cloned()
        else {
            return Ok(());
        };
        let before = self.held.len();
        self.held
            .retain(|held| held.id.as_ref() != Some(&cancelled));
        if self.held.len() != before {
            return Ok(());
        }
        let Some(back_end) = self.back_end.as_mut() else {
            return Ok(());
        };
        let Some(sent) = back_end
            .pending
            .iter()
            .find(|(_, pending)| pending.client_id == cancelled)
            .map(|(id, _)| *id)
        else {
            return Ok(());
        };
        if let Some(params) = message.params.as_mut().and_then(Value::as_object_mut) {
            params.insert("requestId".to_owned(), sent.into());
        }
        let _ = back_end.send(&message).await;
        Ok(())
    }

    /// Passes a client notification to the back end.
    pub(super) async fn forward(&mut self, message: &Message) -> Result<(), AppError> {
        if let (Some(back_end), Some(Kind::Notification { .. })) =
            (self.back_end.as_mut(), message.kind())
        {
            let _ = back_end.send(message).await;
        }
        Ok(())
    }
}

/// The front's error: Mash could not serve this call.
fn unavailable(message: impl Into<String>) -> AppError {
    AppError::new(10, ErrorKind::Internal, message, true)
}

/// Adds `mash_call` to the last page of a tool list.
fn add_mash_call(result: &mut Value) {
    if result
        .get("nextCursor")
        .is_some_and(|cursor| !cursor.is_null())
    {
        return;
    }
    if let Some(tools) = result.get_mut("tools").and_then(Value::as_array_mut) {
        tools.retain(|tool| tool.get("name").and_then(Value::as_str) != Some(MASH_CALL));
        tools.push(mash_call_tool());
    }
}

/// Says, in a tool result, that it came from the Mash that was already
/// running because the installed one failed to start.
fn note(result: &mut Value, reason: &str) {
    if let Some(content) = result.get_mut("content").and_then(Value::as_array_mut) {
        content.push(json!({
            "type": "text",
            "text": format!("\n\nNote: this answer came from the Mash that was already running, not the installed one, which failed to start ({reason})."),
        }));
    }
}

/// Turns a call to `mash_call` into a call to the tool it names, keeping
/// the request's `_meta` (progress tokens). Any other call is unchanged.
pub(super) fn unwrap_mash_call(message: &mut Message) -> Result<(), String> {
    let Some(params) = message.params.as_mut().and_then(Value::as_object_mut) else {
        return Ok(());
    };
    if params.get("name").and_then(Value::as_str) != Some(MASH_CALL) {
        return Ok(());
    }
    let Value::Object(mut call) = params.remove("arguments").unwrap_or_else(|| json!({})) else {
        return Err("mash_call takes an object: {\"tool\": NAME, \"arguments\": {...}}".to_owned());
    };
    let Some(Value::String(tool)) = call.remove("tool") else {
        return Err(
            "mash_call needs `tool`, the name of the Mash tool to call; help lists them".to_owned(),
        );
    };
    if tool == MASH_CALL {
        return Err("mash_call cannot call itself".to_owned());
    }
    let arguments = call.remove("arguments").unwrap_or_else(|| json!({}));
    if !arguments.is_object() {
        return Err("mash_call's `arguments` must be an object".to_owned());
    }
    if let Some(other) = call.keys().next() {
        return Err(format!(
            "mash_call takes only `tool` and `arguments`, not `{other}`"
        ));
    }
    params.insert("name".to_owned(), Value::String(tool));
    params.insert("arguments".to_owned(), arguments);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(arguments: &Value) -> Message {
        Message::request(
            json!(7),
            "tools/call",
            Some(
                json!({"name": MASH_CALL, "arguments": arguments.clone(), "_meta": {"progressToken": 3}}),
            ),
        )
    }

    #[test]
    fn mash_call_becomes_the_named_call_with_its_meta() {
        let mut message = call(&json!({"tool": "search", "arguments": {"query": "x"}}));
        unwrap_mash_call(&mut message).unwrap();
        assert_eq!(
            message.params.unwrap(),
            json!({"name": "search", "arguments": {"query": "x"}, "_meta": {"progressToken": 3}})
        );
        let mut bare = call(&json!({"tool": "help"}));
        unwrap_mash_call(&mut bare).unwrap();
        assert_eq!(bare.params.unwrap()["arguments"], json!({}));
    }

    #[test]
    fn mash_call_refuses_what_it_cannot_send() {
        for (arguments, refusal) in [
            (json!({}), "needs `tool`"),
            (json!({"tool": MASH_CALL}), "cannot call itself"),
            (
                json!({"tool": "help", "arguments": []}),
                "must be an object",
            ),
            (json!({"tool": "help", "query": "x"}), "not `query`"),
            (json!("help"), "takes an object"),
        ] {
            let error = unwrap_mash_call(&mut call(&arguments)).unwrap_err();
            assert!(error.contains(refusal), "{error}");
        }
    }

    #[test]
    fn mash_call_is_listed_once_on_the_last_page() {
        let mut listed = json!({"tools": [{"name": "help"}, {"name": MASH_CALL}]});
        add_mash_call(&mut listed);
        assert_eq!(listed["tools"].as_array().unwrap().len(), 2);
        assert_eq!(listed["tools"][1], mash_call_tool());
        let mut first_page = json!({"tools": [{"name": "help"}], "nextCursor": "2"});
        add_mash_call(&mut first_page);
        assert_eq!(first_page["tools"].as_array().unwrap().len(), 1);
    }
}
