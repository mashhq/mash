//! How an answer was made, in the words the dashboard and agents show, and
//! the usage-log record of the question.
use super::answer::{Answer, How, StepResult, StepState};
use super::plan::Plan;
use crate::config::ResolvedConfig;
use crate::shared::protocol::questions::{
    LoggedChat, LoggedStep, Outcome, Planner, QuestionLog, Surface,
};
use std::collections::BTreeSet;

/// One line per rung the answer rests on, cheapest first.
/// Who reads the findings, and whether they have yet.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    /// The model wrote the answer.
    Written,
    /// The model will, once reading chats is approved.
    Pending,
    /// The calling agent reads them.
    Caller,
}

pub(super) fn lines(plan: &Plan, steps: &[StepResult], reading: Reading) -> Vec<How> {
    let worded = reading == Reading::Written;
    let mut lines = Vec::new();
    for rung in 0..=5u8 {
        let done: Vec<&StepResult> = steps
            .iter()
            .filter(|step| step.rung == rung && step.state != StepState::Failed)
            .collect();
        if done.is_empty() {
            continue;
        }
        let chats = distinct(done.iter().flat_map(|step| &step.items));
        let proxy = done.iter().any(|step| step.proxy.is_some());
        let items: usize = done.iter().map(|step| step.items.len()).sum();
        let label = match rung {
            0 => format!("From {}", counted(items as u64, "saved memory record")),
            1 => {
                let measured = done.iter().any(|step| step.method == "measure");
                let noted = done.iter().any(|step| step.method != "measure");
                match (measured, noted) {
                    (true, false) => "Counted from history".to_owned(),
                    (false, _) => format!(
                        "From notes a model wrote earlier of {}",
                        counted(chats, "chat")
                    ),
                    (true, true) => format!(
                        "Counted from history, and from notes a model wrote earlier of {}",
                        counted(chats, "chat")
                    ),
                }
            }
            2 => format!("Clustered from {}", counted(chats, "chat")),
            3 => {
                let read: usize = plan
                    .steps
                    .iter()
                    .filter_map(|step| match &step.method {
                        super::plan::Method::Read { of } => Some(of),
                        _ => None,
                    })
                    .flatten()
                    .filter_map(|id| steps.iter().find(|step| &step.id == id))
                    .map(|step| step.items.len())
                    .sum();
                if worded {
                    format!("A model's reading of {}", counted(read as u64, "note"))
                } else if reading == Reading::Pending {
                    format!(
                        "A model will read {} once you approve",
                        counted(read as u64, "note")
                    )
                } else {
                    format!("{} for you to read", counted(read as u64, "note"))
                }
            }
            4 => {
                let waiting = done.iter().any(|step| step.state == StepState::Waiting);
                if waiting {
                    "Reading chats with a model waits for your approval".to_owned()
                } else if worded {
                    format!("A model's reading of {}", counted(chats, "chat"))
                } else {
                    format!("{} for you to read", counted(chats, "chat"))
                }
            }
            _ => "Some of it is not recorded".to_owned(),
        };
        lines.push(How {
            rung,
            label,
            chats,
            proxy,
        });
    }
    let read = steps.iter().any(|step| step.rung >= 3);
    if worded && !read {
        lines.push(How {
            rung: 3,
            label: "Worded by a model from the evidence above".into(),
            chats: 0,
            proxy: false,
        });
    }
    lines
}

fn counted(count: u64, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

fn distinct<'a>(items: impl Iterator<Item = &'a super::answer::Item>) -> u64 {
    items
        .filter_map(|item| Some((item.source_id.as_str(), item.chat_id.as_deref()?)))
        .collect::<BTreeSet<_>>()
        .len() as u64
}

/// Report the question to the service's usage log; a failure to log is
/// not the question's failure.
pub(super) async fn log(
    configuration: &ResolvedConfig,
    answer: &Answer,
    surface: Surface,
    planned_by: Planner,
    elapsed_ms: u64,
) {
    let Ok(server) = crate::core::required_shared(configuration) else {
        return;
    };
    let mut chats: Vec<LoggedChat> = answer
        .parts
        .iter()
        .flat_map(|part| &part.citations)
        .filter_map(|citation| {
            Some(LoggedChat {
                node: citation.node.clone()?,
                chat_id: citation.chat_id.clone()?,
            })
        })
        .collect();
    chats.sort_by(|a, b| (&a.node, &a.chat_id).cmp(&(&b.node, &b.chat_id)));
    chats.dedup();
    chats.truncate(50);
    let outcome = if answer.pending.is_some() {
        Outcome::Waiting
    } else {
        Outcome::Answered
    };
    let record = QuestionLog {
        question: answer.question.chars().take(super::MAX_QUESTION).collect(),
        surface,
        planned_by,
        outcome,
        steps: answer
            .steps
            .iter()
            .map(|step| LoggedStep {
                method: step.method.clone(),
                rung: step.rung,
                state: format!("{:?}", step.state).to_lowercase(),
                items: step.items.len() as u64,
                figures: step.figures.len() as u64,
                chats: step.chats,
                elapsed_ms: step.elapsed_ms,
                proxy: step.proxy.is_some(),
            })
            .collect(),
        elapsed_ms,
        input_tokens: answer.spend.input_tokens,
        output_tokens: answer.spend.output_tokens,
        requests: answer.spend.requests,
        cost_usd: answer.spend.cost_usd,
        chats,
    };
    if let Err(error) = crate::shared::client::log_question(server, &record).await {
        tracing::debug!(error = %error.error.message, "the question was not logged");
    }
}

/// Report a question no plan or answer passed the checks for.
pub(super) async fn failed(
    configuration: &ResolvedConfig,
    question: &str,
    surface: Surface,
    planned_by: Planner,
    started: &std::time::Instant,
) {
    let Ok(server) = crate::core::required_shared(configuration) else {
        return;
    };
    let record = QuestionLog {
        question: question.chars().take(super::MAX_QUESTION).collect(),
        surface,
        planned_by,
        outcome: Outcome::Failed,
        steps: Vec::new(),
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        input_tokens: 0,
        output_tokens: 0,
        requests: 0,
        cost_usd: None,
        chats: Vec::new(),
    };
    if let Err(error) = crate::shared::client::log_question(server, &record).await {
        tracing::debug!(error = %error.error.message, "the question was not logged");
    }
}
