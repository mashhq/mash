//! Rung 0's saved answers: the answers a person kept as their own report
//! questions, in the Insights runtime's report storage, removed there when
//! a chat or memory they cite is forgotten. An answer is reused only for
//! the same question over the same scope, and only while the history it
//! read is unchanged.
use super::answer::Answer;
use crate::AppError;
use crate::analytics::{ChatRef, QueryScope};
use crate::config::ResolvedConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(crate) enum Action {
    Get {
        key: String,
    },
    Save {
        saved: Box<Kept>,
    },
    Find {
        question_digest: String,
        scope_digest: String,
    },
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Answers {
    answers: Vec<Kept>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Kept {
    format_version: u32,
    key: String,
    question_digest: String,
    scope_digest: String,
    plan_digest: String,
    source_revision: Option<String>,
    saved_at: String,
    chats: Vec<ChatRef>,
    records: Vec<RecordRef>,
    answer: Answer,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct RecordRef {
    source_id: String,
    record_id: String,
}

/// The words of a question as compared: trimmed, lowercase, single spaces.
pub(super) fn question_digest(question: &str) -> String {
    let normal = question
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    blake3::hash(normal.as_bytes()).to_hex().to_string()
}

pub(super) fn scope_digest(nodes: Option<&Vec<String>>, scope: &QueryScope) -> String {
    let bytes = serde_json::to_vec(&(nodes, scope)).unwrap_or_default();
    blake3::hash(&bytes).to_hex().to_string()
}

/// The key a report section's answer is kept under.
pub fn section_key(scope_key: &str, section_id: &str) -> String {
    blake3::hash(format!("{scope_key}\n{section_id}").as_bytes())
        .to_hex()
        .to_string()
}

/// The answer kept under `key`, if any.
pub(super) async fn get(
    configuration: &ResolvedConfig,
    key: &str,
) -> Result<Option<Answer>, AppError> {
    let found =
        crate::core::insights::question_answers(configuration, Action::Get { key: key.into() })
            .await?;
    Ok(found.answers.into_iter().next().map(|kept| kept.answer))
}

/// A kept answer to the same question over the same scope, whatever report
/// it was kept in, if its history revision is `revision`.
pub(super) async fn find(
    configuration: &ResolvedConfig,
    question: &str,
    nodes: Option<&Vec<String>>,
    scope: &QueryScope,
    revision: &str,
) -> Result<Option<Answer>, AppError> {
    let found = crate::core::insights::question_answers(
        configuration,
        Action::Find {
            question_digest: question_digest(question),
            scope_digest: scope_digest(nodes, scope),
        },
    )
    .await?;
    Ok(found
        .answers
        .into_iter()
        .find(|kept| {
            kept.source_revision.as_deref() == Some(revision) && kept.answer.pending.is_none()
        })
        .map(|kept| kept.answer))
}

/// Keep `answer` under `key`, naming every chat and record it cites so a
/// forget removes it.
pub(super) async fn keep(
    configuration: &ResolvedConfig,
    key: String,
    nodes: Option<&Vec<String>>,
    answer: &Answer,
) -> Result<(), AppError> {
    let mut chats = Vec::new();
    let mut records = Vec::new();
    for step in &answer.steps {
        for item in &step.items {
            if let Some(chat_id) = &item.chat_id {
                chats.push(ChatRef {
                    source_id: item.source_id.clone(),
                    chat_id: chat_id.clone(),
                });
            }
            if let Some(record_id) = &item.record_id {
                records.push(RecordRef {
                    source_id: item.source_id.clone(),
                    record_id: record_id.clone(),
                });
            }
        }
    }
    chats.sort_by(|a, b| (&a.source_id, &a.chat_id).cmp(&(&b.source_id, &b.chat_id)));
    chats.dedup();
    records.sort();
    records.dedup();
    let kept = Kept {
        format_version: 1,
        key,
        question_digest: question_digest(&answer.question),
        scope_digest: scope_digest(nodes, &answer.scope),
        plan_digest: answer.plan.digest(),
        source_revision: answer.source_revision.clone(),
        saved_at: jiff::Timestamp::now()
            .round(jiff::Unit::Second)
            .unwrap_or_else(|_| jiff::Timestamp::now())
            .to_string(),
        chats,
        records,
        answer: answer.clone(),
    };
    crate::core::insights::question_answers(
        configuration,
        Action::Save {
            saved: Box::new(kept),
        },
    )
    .await?;
    Ok(())
}
