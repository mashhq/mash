//! Annotation through the service: the dashboard or an agent asks for an
//! estimate, starts a run against it, follows and cancels it, and reads a
//! chat's annotation; the person corrects one from the dashboard. The
//! service does the work with its own model configuration; this machine only
//! relays, with its credential.
use super::{inspection::source_node, required_shared};
use crate::shared::client::annotations as service;
use crate::shared::protocol::annotations::{
    Cancel, ChatAnnotation, ChatRequest, Claim, Correct, Corrected, Estimate, RunStatus, Selection,
    Start,
};
use crate::{AppError, config::ResolvedConfig};
use serde::{Deserialize, Serialize};

/// What is asked of the service.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Request {
    Estimate(Selection),
    Start(Start),
    Status,
    Cancel(Cancel),
    Chat(ChatRequest),
    /// The person's correction, from the dashboard.
    Correct(Correct),
    /// Summarize one chat through both passes, when the person pressed
    /// Summarize and the service annotates for the group.
    Summarize(ChatRequest),
}

impl Request {
    /// Whether it changes anything: a start writes annotations as it runs,
    /// a cancel stops a run and a correction writes the person's.
    pub const fn writes(&self) -> bool {
        matches!(
            self,
            Self::Start(_) | Self::Cancel(_) | Self::Correct(_) | Self::Summarize(_)
        )
    }
}

/// What the service answered.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum Response {
    Estimate(Estimate),
    Run(RunStatus),
    Chat(ChatAnnotation),
    Corrected(Corrected),
    Chapters(crate::shared::protocol::chapters::ChatChapters),
}

pub(super) async fn execute(
    configuration: &ResolvedConfig,
    request: Request,
) -> Result<Response, AppError> {
    let server = required_shared(configuration)?;
    Ok(match request {
        Request::Estimate(selection) => {
            Response::Estimate(service::estimate(server, &selection).await?)
        }
        Request::Start(start) => Response::Run(service::start(server, &start).await?),
        Request::Status => Response::Run(service::status(server).await?),
        Request::Cancel(cancel) => Response::Run(service::cancel(server, &cancel).await?),
        Request::Chat(mut chat) => {
            chat.node_id = source_node(
                configuration,
                Some(chat.node_id).filter(|node| !node.is_empty()),
            )?;
            Response::Chat(masked(configuration, service::chat(server, &chat).await?))
        }
        Request::Summarize(mut chat) => {
            chat.node_id = source_node(
                configuration,
                Some(chat.node_id).filter(|node| !node.is_empty()),
            )?;
            Response::Chapters(super::inspection::chapters::masked(
                configuration,
                service::summarize(server, &chat).await?,
            ))
        }
        Request::Correct(mut correct) => {
            correct.node_id = source_node(
                configuration,
                Some(correct.node_id).filter(|node| !node.is_empty()),
            )?;
            let mut corrected = service::correct(server, &correct).await?;
            corrected.chat = masked(configuration, corrected.chat);
            Response::Corrected(corrected)
        }
    })
}

/// Every text an annotation carries, masked for this machine.
fn masked(configuration: &ResolvedConfig, mut found: ChatAnnotation) -> ChatAnnotation {
    let output = configuration.redaction.output();
    if let Some(annotation) = &mut found.annotation {
        if let Some(reason) = &mut annotation.reason {
            *reason = output.text(reason);
        }
        for fact in &mut annotation.facts {
            fact.statement = output.text(&fact.statement);
            fact.quote = output.text(&fact.quote);
            if let Claim::Choice { subject, .. } | Claim::Topic { phrase: subject } =
                &mut fact.claim
            {
                *subject = output.text(subject);
            }
        }
    }
    for note in &mut found.chapters {
        for item in &mut note.items {
            item.statement = output.text(&item.statement);
            item.quote = output.text(&item.quote);
            if let crate::shared::protocol::annotations::ItemKind::Choice { subject, .. } =
                &mut item.kind
            {
                *subject = output.text(subject);
            }
        }
    }
    for sentence in &mut found.summary {
        sentence.statement = output.text(&sentence.statement);
    }
    found
}
