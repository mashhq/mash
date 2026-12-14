//! Topics as Mashy writes them. Copying long lists of chat ids left a third
//! of a month out of every topic, so the model numbers instead: the period's
//! chats reach it with a number `n` each, it names its topics, and it assigns
//! every chat to one or two of them by number. Mash turns the numbers back
//! into the chat references the saved writeup holds, and refuses a draft that
//! leaves out more than [`allowance`] chats, naming them.
use mash_app::core::insights::reflection::{ChatRef, Context, Topic};
use serde::Deserialize;
use std::fmt::Write as _;

/// A topic as the model names it; Mash adds its chats.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Named {
    #[schemars(length(max = 40))]
    name: String,
    #[schemars(length(max = 120))]
    description: String,
    #[serde(default)]
    icon: Option<mash_app::records::TopicIcon>,
}

/// One chat's topics: `[n, topic]` or `[n, topic, topic]`, numbered from 1.
pub(super) type Assignment = Vec<u64>;

/// The context as the model reads it: each item of `chats[]`,
/// `repeated_instructions[]` and `similar_instructions[]` numbered `n` from
/// 1, in order, and the Mash plugin's skills as `mash_skills`, so suggestions
/// do not propose what is already there. What agents asked memory for
/// (`memory.leaned_on`) is left out: those records were saved in other
/// months, so a writeup must not be written from them, and Mash shows them
/// itself. The saved context is not changed.
pub(super) fn numbered(context: &Context) -> Result<String, serde_json::Error> {
    let mut value = serde_json::to_value(context)?;
    for list in ["chats", "repeated_instructions", "similar_instructions"] {
        if let Some(items) = value
            .get_mut(list)
            .and_then(serde_json::Value::as_array_mut)
        {
            for (index, item) in items.iter_mut().enumerate() {
                if let Some(fields) = item.as_object_mut() {
                    fields.insert("n".to_owned(), (index + 1).into());
                }
            }
        }
    }
    if let Some(memory) = value
        .get_mut("memory")
        .and_then(serde_json::Value::as_object_mut)
    {
        memory.remove("leaned_on");
    }
    if let Some(fields) = value.as_object_mut() {
        let skills = mash_app::core::setup::plugin_skills()
            .into_iter()
            .map(
                |(name, description)| serde_json::json!({"name": name, "description": description}),
            )
            .collect();
        fields.insert("mash_skills".to_owned(), serde_json::Value::Array(skills));
    }
    serde_json::to_string(&value)
}

/// Listed chats the topics may leave out: a tenth, and at least one. The
/// Insights runtime applies the same rule when it saves
/// (`uncovered_allowance` in `insights/src/mash/insights/reflection/writeup.py`).
pub(super) fn allowance(listed: usize) -> usize {
    (listed / 10).max(1)
}

/// The topics with their chats, or every problem with the assignments, one
/// field a line, for the model to correct.
pub(super) fn topics(
    named: Vec<Named>,
    assignments: &[Assignment],
    context: &Context,
) -> Result<Vec<Topic>, String> {
    let listed = context.chats.len();
    let mut problems = Vec::new();
    // Each chat's topics, by chat number less one.
    let mut chosen: Vec<Vec<usize>> = vec![Vec::new(); listed];
    for (index, assignment) in assignments.iter().enumerate() {
        let field = format!("assignments[{index}]");
        let Some((&chat, topics)) = assignment.split_first() else {
            problems.push(format!("{field}: must be [n, topic] or [n, topic, topic]."));
            continue;
        };
        if topics.is_empty() || topics.len() > 2 {
            problems.push(format!("{field}: must be [n, topic] or [n, topic, topic]."));
            continue;
        }
        let Some(slot) = position(chat, listed).and_then(|chat| chosen.get_mut(chat)) else {
            problems.push(format!("{field}: {chat} is not the n of a chats[] item."));
            continue;
        };
        for &topic in topics {
            match position(topic, named.len()) {
                Some(topic) if !slot.contains(&topic) => slot.push(topic),
                Some(_) => {}
                None => problems.push(format!(
                    "{field}: topic {topic} is not one of the {} topics, numbered from 1.",
                    named.len()
                )),
            }
        }
        if slot.len() > 2 {
            problems.push(format!("{field}: chat {chat} is in more than two topics."));
        }
    }
    let missing: Vec<usize> = chosen
        .iter()
        .enumerate()
        .filter(|(_, topics)| topics.is_empty())
        .map(|(position, _)| position + 1)
        .collect();
    if missing.len() > allowance(listed) {
        let mut line = format!(
            "assignments: {} of the {listed} chats are in no topic; assign each to the topic it belongs to:",
            missing.len()
        );
        for (index, chat) in missing.iter().enumerate() {
            let separator = if index == 0 { " " } else { ", " };
            let _ = write!(line, "{separator}{chat}");
        }
        line.push('.');
        problems.push(line);
    }
    let topics: Vec<Topic> = named
        .into_iter()
        .enumerate()
        .map(|(number, topic)| Topic {
            name: topic.name,
            icon: topic.icon,
            description: topic.description,
            chats: context
                .chats
                .iter()
                .zip(&chosen)
                .filter(|(_, topics)| topics.contains(&number))
                .map(|(chat, _)| ChatRef {
                    source_id: chat.reference.source_id.clone(),
                    chat_id: chat.reference.chat_id.clone(),
                })
                .collect(),
            share: None,
        })
        .collect();
    for (index, topic) in topics.iter().enumerate() {
        if topic.chats.is_empty() {
            problems.push(format!("topics[{index}]: no chat is assigned to it."));
        }
    }
    if problems.is_empty() {
        Ok(topics)
    } else {
        Err(problems.join("\n"))
    }
}

/// A number from 1 as a position from 0, when it is one of `count`.
fn position(number: u64, count: usize) -> Option<usize> {
    usize::try_from(number)
        .ok()
        .and_then(|number| number.checked_sub(1))
        .filter(|&position| position < count)
}
