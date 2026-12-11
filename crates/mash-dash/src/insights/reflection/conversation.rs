//! Mashy writing one month: the context, up to [`MAX_LOOKUPS`] read-only
//! lookups, a draft, Mash's checks, and at most one correction. Nothing is
//! retried beyond that here, and nothing is saved that did not pass; the
//! caller decides whether a reply that was not a draft at all is worth one
//! fresh conversation ([`Unwritten::unreadable`]).
use super::{model, reply, save};
use crate::{
    AppError, Dash,
    assistant::{Lookups, Message},
    config::Assistant,
};
use mash_app::core::insights::reflection::{Context, Reflection};

/// Lookups the model may make in all.
pub(super) const MAX_LOOKUPS: usize = 10;
/// Replies the model may give while looking things up: room for one lookup
/// a reply, and for the reply that writes.
const MAX_ROUNDS: usize = MAX_LOOKUPS + 2;

/// What Mashy works with for one month.
pub(super) struct Writer<'a> {
    pub(super) state: &'a Dash,
    pub(super) assistant: &'a Assistant,
    pub(super) token: &'a str,
    pub(super) lookups: Lookups,
}

/// A writing that saved nothing.
pub(super) struct Unwritten {
    pub(super) error: AppError,
    /// The last reply, after the correction, was not a draft at all: empty,
    /// not JSON, or not shaped as one. Its checks never ran, so no content
    /// was judged.
    pub(super) unreadable: bool,
}

impl From<AppError> for Unwritten {
    fn from(error: AppError) -> Self {
        Self {
            error,
            unreadable: false,
        }
    }
}

/// Have the model write the month and keep what passes Mash's checks.
pub(super) async fn write(
    writer: &mut Writer<'_>,
    context: &Context,
    now: &str,
) -> Result<Reflection, Unwritten> {
    let input = super::topics::numbered(context)
        .map_err(|_| AppError::internal("encode the reflection context"))?;
    if input.len() > model::MAX_INPUT {
        return Err(AppError::usage(
            "This period's reflection context is too large to send. Choose a shorter period.",
        )
        .into());
    }
    let tools = Lookups::tools();
    let mut messages = vec![
        Message::text("system", model::INSTRUCTIONS.to_owned()),
        Message::text("user", input),
    ];
    let (reply, finish_reason) = draft(writer, &mut messages, &tools).await?;
    let problems = match attempt(
        writer,
        context,
        now,
        &reply,
        finish_reason.as_deref(),
        "draft",
    )
    .await
    {
        Ok(reflection) => return Ok(reflection),
        Err(Rejection::Problems(problems) | Rejection::Unread(problems)) => problems,
        Err(Rejection::Failed(error)) => return Err(error.into()),
    };
    // One correction, naming every field that failed; then no more.
    messages.push(Message::text("assistant", reply));
    messages.push(Message::text(
        "user",
        format!(
            "Mash rejected these fields. Return the whole corrected JSON object only, with no other text:\n{problems}"
        ),
    ));
    let corrected =
        model::exchange(writer.assistant, writer.token, &messages, &tools, false).await?;
    let text = corrected.text.unwrap_or_default();
    let finish_reason = corrected.finish_reason.as_deref();
    let failed = |problems: String, unreadable: bool| Unwritten {
        error: AppError::configuration(format!(
            "Mashy's reflection did not pass Mash's checks after one correction, so nothing was saved:\n{problems}"
        )),
        unreadable,
    };
    match attempt(writer, context, now, &text, finish_reason, "correction").await {
        Ok(reflection) => Ok(reflection),
        Err(Rejection::Problems(problems)) => Err(failed(problems, false)),
        Err(Rejection::Unread(problem)) => Err(failed(problem, true)),
        Err(Rejection::Failed(error)) => Err(error.into()),
    }
}

/// Converse until the model writes: it may look things up until the
/// lookups run out, and then must write.
async fn draft(
    writer: &mut Writer<'_>,
    messages: &mut Vec<Message>,
    tools: &[crate::assistant::Tool],
) -> Result<(String, Option<String>), AppError> {
    let mut used = 0;
    for _ in 0..MAX_ROUNDS {
        let look = used < MAX_LOOKUPS;
        let turn = model::exchange(writer.assistant, writer.token, messages, tools, look).await?;
        if turn.calls.is_empty() || !look {
            return Ok((turn.text.unwrap_or_default(), turn.finish_reason));
        }
        messages.push(Message {
            role: "assistant",
            content: turn.text,
            tool_calls: turn.calls.clone(),
            tool_call_id: None,
        });
        for call in turn.calls {
            let answer = if used < MAX_LOOKUPS {
                used += 1;
                let function = &call.function;
                writer
                    .lookups
                    .run(writer.state, &function.name, &function.arguments)
                    .await
            } else {
                model::WRITE_NOW.to_owned()
            };
            messages.push(Message {
                role: "tool",
                content: Some(answer),
                tool_calls: Vec::new(),
                tool_call_id: Some(call.id),
            });
        }
        if used >= MAX_LOOKUPS {
            messages.push(Message::text("user", model::WRITE_NOW.to_owned()));
        }
    }
    Err(AppError::configuration(
        "Mashy kept looking things up and did not write the reflection. Nothing was saved, and it was not retried.",
    ))
}

enum Rejection {
    /// What Mash's checks or the reader found wrong, one field a line: the
    /// model may correct these once.
    Problems(String),
    /// The reply was not a draft; what was wrong with its form, one line.
    Unread(String),
    Failed(AppError),
}

/// Read the reply as a draft and save it through Mash's checks.
async fn attempt(
    writer: &Writer<'_>,
    context: &Context,
    now: &str,
    reply: &str,
    finish_reason: Option<&str>,
    stage: &str,
) -> Result<Reflection, Rejection> {
    let draft = reply::read(reply).map_err(|unread| {
        unread.log(finish_reason, stage);
        Rejection::Unread(unread.problem)
    })?;
    // Assignments that do not hold are corrected before anything is saved.
    let writeup = draft
        .into_writeup(context, writer.assistant.reflection_model(), now)
        .map_err(Rejection::Problems)?;
    save(writer.state, writeup).await.map_err(|error| {
        if error.error.message.contains("invalid_writeup") {
            Rejection::Problems(problems(&error.error.message))
        } else {
            Rejection::Failed(error)
        }
    })
}

/// The field lines of an `invalid_writeup` refusal, without its code.
fn problems(message: &str) -> String {
    message
        .split_once("invalid_writeup")
        .map_or(message, |(_, rest)| rest)
        .trim_start_matches([':', ' '])
        .to_owned()
}
