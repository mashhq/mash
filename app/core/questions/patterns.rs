//! Rung 2: classical analysis in the Insights runtime over what an earlier
//! step found: similar phrases grouped, and the steps that recur in order
//! across chats. No model and no embeddings; the same rows give the same
//! groups.
use super::answer::{Group, Item, Pattern};
use super::run::Run;
use crate::AppError;
use serde::{Deserialize, Serialize};

/// Phrases sent to the runtime at once.
const MAX_ITEMS: usize = 600;
/// Characters of one phrase sent.
const MAX_TEXT: usize = 600;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Group,
    Sequence,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Phrase {
    handle: String,
    text: String,
    chat: String,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Input {
    pub(crate) kind: Kind,
    pub(crate) items: Vec<Phrase>,
    pub(crate) anchor: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Output {
    groups: Vec<FoundGroup>,
    patterns: Vec<FoundPattern>,
    #[serde(default)]
    anchored_chats: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct FoundGroup {
    label: String,
    items: Vec<String>,
    chats: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct FoundPattern {
    steps: Vec<String>,
    example: Vec<String>,
    chats: u64,
}

/// What a grouping or sequence found.
pub(super) struct Found {
    pub groups: Vec<Group>,
    pub patterns: Vec<Pattern>,
    pub figures: Vec<super::answer::Figure>,
    pub truncated: bool,
}

pub(super) async fn run(
    run: &mut Run<'_>,
    kind: Kind,
    items: &[Item],
    anchor: &[String],
) -> Result<Found, AppError> {
    let phrases: Vec<Phrase> = items
        .iter()
        .filter(|item| !item.text.trim().is_empty())
        .take(MAX_ITEMS)
        .map(|item| Phrase {
            handle: item.handle.clone(),
            text: item.text.chars().take(MAX_TEXT).collect(),
            chat: format!(
                "{}:{}",
                item.source_id,
                item.chat_id.as_deref().unwrap_or_default()
            ),
        })
        .collect();
    let truncated = items.len() > MAX_ITEMS;
    let output = crate::core::insights::question_patterns(
        run.configuration,
        Input {
            kind,
            items: phrases,
            anchor: anchor.to_vec(),
        },
    )
    .await?;
    let known = |handle: &String| items.iter().any(|item| &item.handle == handle);
    let mut found = Found {
        groups: Vec::new(),
        patterns: Vec::new(),
        figures: Vec::new(),
        truncated,
    };
    for group in output.groups {
        if !group.items.iter().all(known) {
            return Err(AppError::usage(
                "Mash Insights grouped phrases the question did not send",
            ));
        }
        let figure = run.figure(
            &format!("chats in group {}", group.label),
            count(group.chats),
            "chats",
        );
        found.groups.push(Group {
            label: group.label,
            items: group.items,
            chats: group.chats,
            figure: figure.handle.clone(),
        });
        found.figures.push(figure);
    }
    if !anchor.is_empty() {
        let figure = run.figure(
            &format!("chats with something matching {}", anchor.join(", ")),
            count(output.anchored_chats),
            "chats",
        );
        found.figures.push(figure);
    }
    for pattern in output.patterns {
        if !pattern.example.iter().all(known) {
            return Err(AppError::usage(
                "Mash Insights named phrases the question did not send",
            ));
        }
        let figure = run.figure(
            &format!("chats going {}", pattern.steps.join(" → ")),
            count(pattern.chats),
            "chats",
        );
        found.patterns.push(Pattern {
            steps: pattern.steps,
            example: pattern.example,
            chats: pattern.chats,
            figure: figure.handle.clone(),
        });
        found.figures.push(figure);
    }
    Ok(found)
}

#[expect(clippy::cast_precision_loss, reason = "a count shown to a reader")]
const fn count(value: u64) -> f64 {
    value as f64
}
