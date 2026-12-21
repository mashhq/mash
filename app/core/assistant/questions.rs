//! Collect the service's answer stream for clients that return one result.
use super::{AppError, local_status};
use crate::core::Paths;
use crate::shared::protocol::assistant::{Ask, Event, Question, Reason};
use serde::Serialize;

const MAX_EVENT_BYTES: usize = 512 * 1024;
const MAX_ANSWER_BYTES: usize = 64 * 1024;

#[derive(Serialize)]
pub struct Answer {
    pub answer: String,
    #[serde(flatten)]
    pub outcome: Outcome,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    Complete,
    Partial,
    Failed { reason: Reason, message: String },
}

/// Send one question. The caller owns the future and can cancel the stream.
pub async fn ask<F: std::future::Future<Output = ()> + Send>(
    paths: &Paths,
    ask: Ask,
    conversation_id: Option<&str>,
    mut searching: impl FnMut() -> F + Send,
) -> Result<Answer, AppError> {
    ask.validate()?;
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
    let mut response = crate::shared::client::assistant::ask_in_conversation(
        &server,
        &Question { ask, local },
        conversation_id,
    )
    .await?;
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
                    searching().await;
                }
                Some(Event::Text { delta }) => {
                    if answer.len() + delta.len() > MAX_ANSWER_BYTES {
                        return Err(AppError::shared("Mashy’s answer exceeded its size limit"));
                    }
                    answer.push_str(&delta);
                }
                Some(Event::Done { partial }) => {
                    return Ok(Answer {
                        answer,
                        outcome: if partial {
                            Outcome::Partial
                        } else {
                            Outcome::Complete
                        },
                    });
                }
                Some(Event::Failed { reason, message }) => {
                    return Ok(Answer {
                        answer: String::new(),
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
