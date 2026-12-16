//! Annotation through the service: the dashboard or an agent asks for an
//! estimate, starts a run against it, follows and cancels it, and reads a
//! chat's annotation; the person corrects one from the dashboard. The
//! service does the work with its own model configuration; this machine only
//! relays, with its credential. Background annotation's state is read the
//! same way, and the person's decisions about it come from the dashboard.
use super::{inspection::source_node, required_shared};
use crate::shared::client::annotations as service;
use crate::shared::protocol::annotations::{
    Cancel, ChatAnnotation, ChatRequest, Claim, Correct, Corrected, Estimate, RunStatus, Selection,
    Start, background,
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
    /// Background annotation: its state, queue and spend.
    Background,
    /// What approving background annotation's version would mean.
    BackgroundEstimate,
    /// The person's decision about background annotation, from the dashboard.
    BackgroundChange(background::Change),
    /// The group's topics, those of a scope's chats when it names one.
    Topics(crate::shared::protocol::topics::Request),
}

impl Request {
    /// Whether it changes anything: a start writes annotations as it runs,
    /// a cancel stops a run and a correction writes the person's.
    pub const fn writes(&self) -> bool {
        matches!(
            self,
            Self::Start(_)
                | Self::Cancel(_)
                | Self::Correct(_)
                | Self::Summarize(_)
                | Self::BackgroundChange(_)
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
    Background(Box<background::Status>),
    BackgroundEstimate(background::Estimate),
    Topics(crate::shared::protocol::topics::Topics),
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
        Request::Background => Response::Background(Box::new(masked_background(
            configuration,
            service::background(server).await?,
        ))),
        Request::BackgroundEstimate => {
            Response::BackgroundEstimate(service::background_estimate(server).await?)
        }
        Request::BackgroundChange(change) => Response::Background(Box::new(masked_background(
            configuration,
            service::background_change(server, &change).await?,
        ))),
        Request::Topics(topics) => {
            let output = configuration.redaction.output();
            let mut found = service::topics(server, &topics).await?;
            for topic in &mut found.topics {
                topic.title = topic.title.as_deref().map(|text| output.text(text));
                topic.description = topic.description.as_deref().map(|text| output.text(text));
            }
            for subject in &mut found.subjects {
                subject.title = subject.title.as_deref().map(|text| output.text(text));
                for variant in &mut subject.variants {
                    *variant = output.text(variant);
                }
            }
            Response::Topics(found)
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

/// The chat titles and project names background annotation's state shows,
/// masked for this machine.
fn masked_background(
    configuration: &ResolvedConfig,
    mut status: background::Status,
) -> background::Status {
    let output = configuration.redaction.output();
    for chat in &mut status.sending {
        if let Some(title) = &mut chat.title {
            *title = output.text(title);
        }
    }
    for exclusion in &mut status.exclusions {
        if let Some(label) = &mut exclusion.label {
            *label = output.text(label);
        }
    }
    status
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
    for subject in &mut found.subjects {
        subject.variant = output.text(&subject.variant);
        subject.title = subject.title.as_deref().map(|title| output.text(title));
    }
    for topic in &mut found.topics {
        topic.phrase = output.text(&topic.phrase);
        for step in &mut topic.path {
            step.title = step.title.as_deref().map(|title| output.text(title));
        }
    }
    found
}
