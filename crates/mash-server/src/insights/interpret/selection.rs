use crate::{AppError, redaction};
use mash_model::role::Role;
use mash_protocol::{
    analytics::Dataset,
    insights::interpret::{Filters, Group, Interpretation, Kind},
};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_MESSAGES: usize = 80;
pub const MAX_CONTENT_CHARS: usize = 64_000;
pub const MAX_MESSAGE_CHARS: usize = 4000;

#[derive(Debug, serde::Serialize)]
pub struct Dialogue {
    pub source_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub role: Role,
    pub content: String,
    pub created_at: Option<i64>,
}

pub struct Selection {
    pub messages: Vec<Dialogue>,
    pub matched: usize,
    pub truncated: bool,
}

pub fn select(dataset: &Dataset, filters: &Filters) -> Selection {
    let sources: BTreeSet<_> = dataset
        .sources
        .iter()
        .filter(|source| filters.nodes.is_empty() || filters.nodes.contains(&source.node))
        .map(|source| source.id.as_str())
        .collect();
    let chats: BTreeSet<_> = dataset
        .chats
        .iter()
        .filter(|chat| sources.contains(chat.source_id.as_str()))
        .filter(|chat| filters.agents.is_empty() || filters.agents.contains(&chat.agent))
        .filter(|chat| {
            filters.exporters.is_empty()
                || chat
                    .agent
                    .exporter(&chat.id)
                    .is_some_and(|name| filters.exporters.iter().any(|wanted| wanted == name))
        })
        .filter(|chat| {
            filters.projects.is_empty()
                || [&chat.project, &chat.project_key]
                    .into_iter()
                    .flatten()
                    .any(|project| filters.projects.contains(project))
        })
        .map(|chat| (chat.source_id.as_str(), chat.id.as_str()))
        .collect();
    let mut matched: Vec<_> = dataset
        .messages
        .iter()
        .filter(|message| matches!(message.role, Role::User | Role::Assistant))
        .filter(|message| chats.contains(&(message.source_id.as_str(), message.chat_id.as_str())))
        .filter(|message| {
            filters
                .from
                .is_none_or(|from| message.created_at.is_some_and(|time| time >= from))
        })
        .filter(|message| {
            filters
                .to
                .is_none_or(|to| message.created_at.is_some_and(|time| time < to))
        })
        .collect();
    matched.sort_by_key(|message| {
        (
            message.created_at,
            &message.source_id,
            &message.chat_id,
            message.ordinal,
        )
    });
    let total = matched.len();
    let mut remaining = MAX_CONTENT_CHARS;
    let mut truncated = total > MAX_MESSAGES;
    let mut messages = Vec::new();
    for message in matched.into_iter().rev().take(MAX_MESSAGES) {
        if remaining == 0 {
            truncated = true;
            break;
        }
        let content = redaction::Policy::ON.text(&message.content);
        let cap = remaining.min(MAX_MESSAGE_CHARS);
        let kept: String = content.chars().take(cap).collect();
        let count = kept.chars().count();
        truncated |= content.chars().count() > count;
        remaining -= count;
        messages.push(Dialogue {
            source_id: message.source_id.clone(),
            chat_id: message.chat_id.clone(),
            message_id: message.id.clone(),
            role: message.role.clone(),
            content: kept,
            created_at: message.created_at,
        });
    }
    messages.reverse();
    Selection {
        messages,
        matched: total,
        truncated,
    }
}

pub fn validate(
    interpretation: &mut Interpretation,
    kind: Kind,
    selected: &Selection,
) -> Result<(), AppError> {
    let invalid = || {
        AppError::configuration("The model returned an unsupported or ungrounded interpretation.")
    };
    if kind == Kind::Sql {
        if interpretation
            .sql
            .as_ref()
            .is_none_or(|sql| sql.trim().is_empty() || sql.len() > 100_000)
            || !interpretation.groups.is_empty()
        {
            return Err(invalid());
        }
        interpretation.sql = interpretation
            .sql
            .as_ref()
            .map(|sql| redaction::Policy::ON.text(sql));
        return Ok(());
    }
    if interpretation.sql.is_some() || interpretation.groups.len() > 12 {
        return Err(invalid());
    }
    let messages: BTreeMap<_, _> = selected
        .messages
        .iter()
        .map(|message| {
            (
                (
                    message.source_id.as_str(),
                    message.chat_id.as_str(),
                    message.message_id.as_str(),
                ),
                message.content.as_str(),
            )
        })
        .collect();
    for group in &mut interpretation.groups {
        if group.title.trim().is_empty()
            || group.title.len() > 300
            || group.summary.len() > 4000
            || group.evidence.is_empty()
            || group.evidence.len() > 20
            || group.measurements.len() > 20
        {
            return Err(invalid());
        }
        for evidence in &group.evidence {
            let key = (
                evidence.source_id.as_str(),
                evidence.chat_id.as_str(),
                evidence.message_id.as_str(),
            );
            let Some(content) = messages.get(&key) else {
                return Err(invalid());
            };
            if evidence.quote.trim().is_empty()
                || evidence.quote.len() > 4000
                || !content.contains(&evidence.quote)
            {
                return Err(invalid());
            }
        }
        if matches!(kind, Kind::RepeatedInstructions | Kind::RecurringProblems) {
            let distinct: BTreeSet<_> = group
                .evidence
                .iter()
                .map(|evidence| {
                    (
                        evidence.source_id.as_str(),
                        evidence.chat_id.as_str(),
                        evidence.message_id.as_str(),
                    )
                })
                .collect();
            if distinct.len() < 2 {
                return Err(invalid());
            }
        }
        validate_measurements(group)?;
        group.title = redaction::Policy::ON.text(&group.title);
        group.summary = redaction::Policy::ON.text(&group.summary);
    }
    Ok(())
}

fn validate_measurements(group: &mut Group) -> Result<(), AppError> {
    for value in &mut group.measurements {
        if value.name.trim().is_empty()
            || value.name.len() > 200
            || value.value.trim().is_empty()
            || value.value.len() > 1000
            || value.unit.as_ref().is_some_and(|unit| unit.len() > 100)
            || !group
                .evidence
                .iter()
                .any(|evidence| evidence.quote.contains(&value.value))
        {
            return Err(AppError::configuration(
                "The model returned an unsupported or ungrounded measurement.",
            ));
        }
        value.name = redaction::Policy::ON.text(&value.name);
        value.value = redaction::Policy::ON.text(&value.value);
        value.unit = value
            .unit
            .as_ref()
            .map(|unit| redaction::Policy::ON.text(unit));
    }
    Ok(())
}
