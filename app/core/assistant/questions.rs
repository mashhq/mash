//! Collect the service's answer stream for clients that return one result.
use super::{AppError, local_status};
use crate::core::Paths;
use crate::shared::protocol::assistant::{
    Ask, Event, Gap, Question, Reason, ToolQuestion,
    caller_tools::{CallerToolRequest, CallerTools},
};
use serde::Serialize;

const MAX_EVENT_BYTES: usize = 512 * 1024;
const MAX_ANSWER_BYTES: usize = 64 * 1024;

#[derive(Serialize)]
pub struct Answer {
    pub answer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff: Option<Handoff>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_requests: Vec<CallerToolRequest>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Serialize)]
pub struct Handoff {
    pub gaps: Vec<Gap>,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Complete,
    Partial,
    NeedsTools,
    Failed { reason: Reason, message: String },
}

/// Send one question. The caller owns the future and can cancel the stream.
pub async fn ask<F: std::future::Future<Output = ()> + Send>(
    paths: &Paths,
    ask: Ask,
    conversation_id: Option<&str>,
    want_handoff: bool,
    caller: CallerTools,
    searching: impl FnMut() -> F + Send,
) -> Result<Answer, AppError> {
    ask.validate()?;
    caller.validate()?;
    let path = paths.configuration()?;
    let (server, local) = crate::blocking(move || {
        let config = crate::config::load(Some(&path))?;
        if config
            .assistant
            .as_ref()
            .is_some_and(|assistant| !assistant.enabled)
        {
            return Err(AppError::usage("Mashy is disabled on this machine"));
        }
        let local = local_status(&config);
        let server = config
            .shared
            .ok_or_else(|| AppError::usage("no Mash service is configured"))?;
        Ok((server, local))
    })
    .await?;
    let question = Question { ask, local };
    let caller_tools = !caller.is_empty();
    let response = if caller_tools {
        crate::shared::client::assistant::ask_with_tools(
            &server,
            &ToolQuestion { question, caller },
            conversation_id,
        )
        .await?
    } else {
        crate::shared::client::assistant::ask_in_conversation(
            &server,
            &question,
            conversation_id,
            want_handoff,
        )
        .await?
    };
    collect(response, want_handoff, caller_tools, searching).await
}

async fn collect<F: std::future::Future<Output = ()> + Send>(
    mut response: reqwest::Response,
    want_handoff: bool,
    caller_tools: bool,
    mut searching: impl FnMut() -> F + Send,
) -> Result<Answer, AppError> {
    if !response.status().is_success() {
        return Err(crate::shared::client::assistant::question_error(response).await);
    }
    if !response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .is_some_and(|kind| kind.as_bytes().starts_with(b"text/event-stream"))
    {
        return Err(AppError::shared(
            "the Mash service did not return an assistant event stream",
        ));
    }

    let mut answer = String::new();
    let mut handoff = None;
    let mut tool_requests = Vec::new();
    let mut line = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| interrupted())? {
        for segment in chunk.split_inclusive(|byte| *byte == b'\n') {
            if line.len() + segment.len() > MAX_EVENT_BYTES {
                return Err(AppError::shared("a Mashy event exceeded its size limit"));
            }
            line.extend_from_slice(segment);
            if !line.ends_with(b"\n") {
                continue;
            }
            let event = line
                .strip_prefix(b"data:")
                .map(serde_json::from_slice::<Event>)
                .transpose()
                .map_err(|_| {
                    AppError::shared("the Mash service sent an invalid assistant event")
                })?;
            line.clear();
            match event {
                Some(Event::Searching) => {
                    answer.clear();
                    handoff = None;
                    tool_requests.clear();
                    searching().await;
                }
                Some(Event::Text { delta }) => {
                    if answer.len() + delta.len() > MAX_ANSWER_BYTES {
                        return Err(AppError::shared("Mashy’s answer exceeded its size limit"));
                    }
                    answer.push_str(&delta);
                }
                Some(Event::Handoff { gaps }) => {
                    if want_handoff {
                        handoff = Some(Handoff { gaps });
                    }
                }
                Some(Event::CallerTools { requests }) => {
                    if caller_tools {
                        tool_requests = requests;
                    }
                }
                Some(Event::Done { partial }) => {
                    let partial = partial || (want_handoff && handoff.is_none());
                    return Ok(Answer {
                        answer,
                        handoff,
                        outcome: if !tool_requests.is_empty() {
                            Outcome::NeedsTools
                        } else if partial {
                            Outcome::Partial
                        } else {
                            Outcome::Complete
                        },
                        tool_requests,
                    });
                }
                Some(Event::Failed { reason, message }) => {
                    return Ok(Answer {
                        answer: String::new(),
                        handoff: None,
                        tool_requests: Vec::new(),
                        outcome: Outcome::Failed { reason, message },
                    });
                }
                None => {}
            }
        }
    }
    Err(interrupted())
}

fn interrupted() -> AppError {
    AppError::shared("the Mashy answer was interrupted before it finished")
}
